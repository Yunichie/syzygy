use std::f64::consts::{FRAC_PI_2, PI, TAU};

use crate::bodies::BodyPlace;
use crate::select::{self, Selected, Target};
use crate::{BODY_COUNT, Core};

const MIN_FOV_RAD: f64 = PI / 180.0;
const MAX_FOV_RAD: f64 = PI;
const GLIDE_DECAY_S: f64 = 0.35;
const GLIDE_STOP_DP_PER_S: f64 = 20.0;
const EARTH_ROTATION_RAD_PER_S: f64 = 7.292_115_146_706_979e-5;
const TICK_PX: f64 = 0.5;
const SELECT_RADIUS_DP: f64 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Resize {
        width_px: u32,
        height_px: u32,
        pixels_per_dp: f64,
    },
    DragStart {
        x_px: f64,
        y_px: f64,
    },
    DragTo {
        x_px: f64,
        y_px: f64,
    },
    DragEnd {
        velocity_x_px_per_s: f64,
        velocity_y_px_per_s: f64,
    },
    Zoom {
        scale: f64,
    },
    SetObserver {
        observer: astro::Observer,
    },
    Select {
        x_px: f64,
        y_px: f64,
    },
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    anchor: [f64; 3],
    finger_px: [f64; 2],
}

#[derive(Clone, Copy, Debug)]
struct Glide {
    velocity_px_per_s: [f64; 2],
    last_ns: Option<u64>,
}

#[derive(Debug)]
pub struct Sky {
    width_px: u32,
    height_px: u32,
    pixels_per_dp: f64,
    azimuth_rad: f64,
    altitude_rad: f64,
    fov_rad: f64,
    horizontal_from_icrs: [[f64; 3]; 3],
    places: [Option<BodyPlace>; BODY_COUNT],
    selection: Option<Target>,
    observer: astro::Observer,
    core: Core,
    draw: render::DrawList,
    drag: Option<Drag>,
    glide: Option<Glide>,
    dirty: bool,
    deadline_ns: Option<u64>,
}

impl Sky {
    pub fn new(
        core: Core,
        width_px: u32,
        height_px: u32,
        pixels_per_dp: f64,
        utc: astro::Utc,
        observer: astro::Observer,
    ) -> Self {
        Self {
            width_px,
            height_px,
            pixels_per_dp,
            azimuth_rad: PI,
            altitude_rad: PI / 6.0,
            fov_rad: FRAC_PI_2,
            horizontal_from_icrs: astro::horizontal_from_icrs(utc, observer),
            places: [None; BODY_COUNT],
            selection: None,
            observer,
            core,
            draw: render::DrawList {
                camera: render::Camera {
                    world_to_view: [[0.0; 3]; 3],
                    fov_rad: 0.0,
                    zenith_view: [0.0; 3],
                },
                bodies: Vec::with_capacity(BODY_COUNT),
                labels: Vec::new(),
            },
            drag: None,
            glide: None,
            dirty: true,
            deadline_ns: None,
        }
    }

    pub fn handle(&mut self, command: Command) {
        match command {
            Command::Resize {
                width_px,
                height_px,
                pixels_per_dp,
            } => {
                self.width_px = width_px;
                self.height_px = height_px;
                self.pixels_per_dp = pixels_per_dp;
                self.dirty = true;
            }
            Command::DragStart { x_px, y_px } => {
                if let Some(anchor) = self.unproject([x_px, y_px]) {
                    self.glide = None;
                    self.drag = Some(Drag {
                        anchor,
                        finger_px: [x_px, y_px],
                    });
                }
            }
            Command::DragTo { x_px, y_px } => {
                if let Some(drag) = &mut self.drag {
                    drag.finger_px = [x_px, y_px];
                    let Drag { anchor, finger_px } = *drag;
                    self.solve(anchor, finger_px);
                }
            }
            Command::DragEnd {
                velocity_x_px_per_s,
                velocity_y_px_per_s,
            } => {
                if self.drag.take().is_some()
                    && velocity_x_px_per_s.hypot(velocity_y_px_per_s) > 0.0
                {
                    self.glide = Some(Glide {
                        velocity_px_per_s: [velocity_x_px_per_s, velocity_y_px_per_s],
                        last_ns: None,
                    });
                }
            }
            Command::Zoom { scale } => {
                if self.pixels_per_unit().is_none() {
                    return;
                }
                self.fov_rad = (self.fov_rad / scale).clamp(MIN_FOV_RAD, MAX_FOV_RAD);
                self.dirty = true;
                if let Some(Drag { anchor, finger_px }) = self.drag {
                    self.solve(anchor, finger_px);
                }
            }
            Command::SetObserver { observer } => {
                self.observer = observer;
                self.dirty = true;
            }
            Command::Select { x_px, y_px } => {
                let bodies =
                    astro::Body::ALL
                        .into_iter()
                        .zip(self.places)
                        .filter_map(|(body, place)| {
                            place.map(|place| (Target::Body(body), place.direction, place.v_mag))
                        });
                let stars = (0..self.core.star_count()).filter_map(|index| {
                    Some((
                        Target::Star(index),
                        self.core.star_direction(index)?,
                        self.core.star_v_mag(index)?,
                    ))
                });
                let candidates = bodies.chain(stars).filter_map(|(target, icrs, v_mag)| {
                    let horizontal = rotate(self.horizontal_from_icrs, icrs);
                    if horizontal[2] < 0.0 {
                        return None;
                    }
                    Some((target, self.project(horizontal)?, v_mag))
                });
                self.selection = select::pick(
                    candidates,
                    [x_px, y_px],
                    SELECT_RADIUS_DP * self.pixels_per_dp,
                );
                self.dirty = true;
            }
        }
    }

    pub fn frame(&mut self, now_ns: u64, utc: astro::Utc) -> Option<&render::DrawList> {
        self.step_glide(now_ns);
        let due = self
            .deadline_ns
            .is_some_and(|deadline_ns| now_ns >= deadline_ns);
        if !self.dirty && !due {
            return None;
        }
        self.dirty = false;
        self.horizontal_from_icrs = astro::horizontal_from_icrs(utc, self.observer);
        self.draw.bodies.clear();
        self.places = self.core.bodies.places(utc, self.observer);
        self.draw
            .bodies
            .extend(self.core.bodies.points(&self.places));
        self.deadline_ns = self
            .tick_interval_ns()
            .and_then(|interval_ns| now_ns.checked_add(interval_ns));
        self.draw.camera = self.camera();
        Some(&self.draw)
    }

    pub fn selected(&self) -> Option<Selected> {
        let target = self.selection?;
        let (icrs, v_mag) = match target {
            Target::Body(body) => {
                let index = astro::Body::ALL.iter().position(|&each| each == body)?;
                let place = self.places[index]?;
                (place.direction, place.v_mag)
            }
            Target::Star(index) => (
                self.core.star_direction(index)?,
                self.core.star_v_mag(index)?,
            ),
        };
        let horizontal = rotate(self.horizontal_from_icrs, icrs);
        Some(Selected {
            target,
            v_mag,
            altitude_rad: horizontal[2].atan2(horizontal[0].hypot(horizontal[1])),
            azimuth_rad: azimuth_rad(horizontal).rem_euclid(TAU),
        })
    }

    pub fn core(&self) -> &Core {
        &self.core
    }

    pub fn star_points(&self) -> &[render::PointInstance] {
        &self.core.star_points
    }

    pub fn next_frame_ns(&self) -> Option<u64> {
        self.deadline_ns
    }

    pub fn is_animating(&self) -> bool {
        self.glide.is_some()
    }

    fn step_glide(&mut self, now_ns: u64) {
        let Some(mut glide) = self.glide else {
            return;
        };
        self.dirty = true;
        if let Some(last_ns) = glide.last_ns {
            let dt_s = now_ns.saturating_sub(last_ns) as f64 / 1e9;
            let decay = (-dt_s / GLIDE_DECAY_S).exp();
            let travel_s = GLIDE_DECAY_S * (1.0 - decay);
            let [velocity_x, velocity_y] = glide.velocity_px_per_s;
            let centre_px = [
                f64::from(self.width_px) / 2.0,
                f64::from(self.height_px) / 2.0,
            ];
            if let (Some(anchor), Some(pixels_per_unit)) =
                (self.unproject(centre_px), self.pixels_per_unit())
            {
                let speed_px_per_s = velocity_x.hypot(velocity_y);
                let turn_rad = (2.0 * speed_px_per_s * travel_s / pixels_per_unit).min(FRAC_PI_2);
                let step_s = pixels_per_unit * (turn_rad / 2.0).tan() / speed_px_per_s;
                self.solve(
                    anchor,
                    [
                        centre_px[0] + velocity_x * step_s,
                        centre_px[1] + velocity_y * step_s,
                    ],
                );
            }
            glide.velocity_px_per_s = [velocity_x * decay, velocity_y * decay];
        }
        glide.last_ns = Some(now_ns);
        let [velocity_x, velocity_y] = glide.velocity_px_per_s;
        self.glide = (velocity_x.hypot(velocity_y) >= GLIDE_STOP_DP_PER_S * self.pixels_per_dp)
            .then_some(glide);
    }

    fn solve(&mut self, anchor: [f64; 3], finger_px: [f64; 2]) {
        let Some(view) = self.view_direction(finger_px) else {
            return;
        };
        let radius = view[1].hypot(view[2]);
        let phase_rad = view[2].atan2(view[1]);
        if radius > 0.0 && anchor[2].abs() <= radius {
            let half_rad = (anchor[2] / radius).acos();
            let current_rad = self.altitude_rad;
            let offset_from_current =
                |root_rad: f64| (root_rad - current_rad + PI).rem_euclid(TAU) - PI;
            let mut offset_rad = offset_from_current(half_rad - phase_rad);
            let other_rad = offset_from_current(-half_rad - phase_rad);
            if other_rad.abs() < offset_rad.abs() {
                offset_rad = other_rad;
            }
            self.altitude_rad = current_rad + offset_rad;
        }
        self.altitude_rad = self.altitude_rad.clamp(-FRAC_PI_2, FRAC_PI_2);
        let world = view_to_world(&world_to_view(0.0, self.altitude_rad), view);
        self.azimuth_rad = (azimuth_rad(anchor) - azimuth_rad(world)).rem_euclid(TAU);
        self.dirty = true;
    }

    fn camera(&self) -> render::Camera {
        render::Camera {
            world_to_view: multiply(
                world_to_view(self.azimuth_rad, self.altitude_rad),
                self.horizontal_from_icrs,
            )
            .map(|row| row.map(to_f32)),
            fov_rad: to_f32(self.fov_rad),
            zenith_view: world_to_view(self.azimuth_rad, self.altitude_rad)
                .map(|row| to_f32(row[2])),
        }
    }

    fn tick_interval_ns(&self) -> Option<u64> {
        let pixels_per_unit = self.pixels_per_unit()?;
        let corner_px = f64::from(self.width_px).hypot(f64::from(self.height_px)) / 2.0;
        let fastest_px_per_rad =
            pixels_per_unit / 2.0 * (1.0 + (corner_px / pixels_per_unit).powi(2));
        let interval_s = TICK_PX / (EARTH_ROTATION_RAD_PER_S * fastest_px_per_rad);
        let interval = std::time::Duration::try_from_secs_f64(interval_s).ok()?;
        u64::try_from(interval.as_nanos()).ok()
    }

    fn pixels_per_unit(&self) -> Option<f64> {
        let shorter_px = self.width_px.min(self.height_px);
        (shorter_px > 0).then(|| f64::from(shorter_px) / 2.0 / (self.fov_rad / 4.0).tan())
    }

    fn project(&self, world: [f64; 3]) -> Option<[f64; 2]> {
        let pixels_per_unit = self.pixels_per_unit()?;
        let [x, y, z] = rotate(world_to_view(self.azimuth_rad, self.altitude_rad), world);
        if z > 0.99 {
            return None;
        }
        Some([
            f64::from(self.width_px) / 2.0 + pixels_per_unit * x / (1.0 - z),
            f64::from(self.height_px) / 2.0 - pixels_per_unit * y / (1.0 - z),
        ])
    }

    fn unproject(&self, screen_px: [f64; 2]) -> Option<[f64; 3]> {
        let view = self.view_direction(screen_px)?;
        Some(view_to_world(
            &world_to_view(self.azimuth_rad, self.altitude_rad),
            view,
        ))
    }

    fn view_direction(&self, screen_px: [f64; 2]) -> Option<[f64; 3]> {
        let pixels_per_unit = self.pixels_per_unit()?;
        let x = (screen_px[0] - f64::from(self.width_px) / 2.0) / pixels_per_unit;
        let y = (f64::from(self.height_px) / 2.0 - screen_px[1]) / pixels_per_unit;
        let radius_squared = x * x + y * y;
        let denominator = 1.0 + radius_squared;
        Some([
            2.0 * x / denominator,
            2.0 * y / denominator,
            (radius_squared - 1.0) / denominator,
        ])
    }
}

fn world_to_view(azimuth_rad: f64, altitude_rad: f64) -> [[f64; 3]; 3] {
    let (sin_az, cos_az) = azimuth_rad.sin_cos();
    let (sin_alt, cos_alt) = altitude_rad.sin_cos();
    [
        [-sin_az, -cos_az, 0.0],
        [-sin_alt * cos_az, sin_alt * sin_az, cos_alt],
        [-cos_alt * cos_az, cos_alt * sin_az, -sin_alt],
    ]
}

fn multiply(left: [[f64; 3]; 3], right: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    left.map(|row| {
        [0, 1, 2].map(|column| {
            row[0] * right[0][column] + row[1] * right[1][column] + row[2] * right[2][column]
        })
    })
}

fn view_to_world(world_to_view: &[[f64; 3]; 3], view: [f64; 3]) -> [f64; 3] {
    let [right, up, back] = world_to_view;
    [0, 1, 2].map(|axis| right[axis] * view[0] + up[axis] * view[1] + back[axis] * view[2])
}

fn rotate(matrix: [[f64; 3]; 3], vector: [f64; 3]) -> [f64; 3] {
    matrix.map(|row| row[0] * vector[0] + row[1] * vector[1] + row[2] * vector[2])
}

fn azimuth_rad(world: [f64; 3]) -> f64 {
    (-world[1]).atan2(world[0])
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the renderer takes f32 unit vectors, angles, sizes and colours"
)]
pub(crate) fn to_f32(value: f64) -> f32 {
    value as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME_NS: u64 = 16_700_000;
    const EVENING_UNIX_MS: i64 = 1_796_760_000_000;

    fn utc_at(now_ns: u64) -> astro::Utc {
        let Some(utc) = i64::try_from(now_ns / 1_000_000)
            .ok()
            .and_then(|ms| astro::Utc::from_unix_ms(EVENING_UNIX_MS + ms))
        else {
            panic!("{now_ns} ns after the evening is out of range");
        };
        utc
    }

    fn golden_core() -> Core {
        let Ok((core, _)) = crate::open_core(
            include_bytes!("../../skydata/tests/data/golden.syzp"),
            "Etc/UTC",
            utc_at(0),
        ) else {
            panic!("the golden pack did not read");
        };
        core
    }

    fn sky(width_px: u32, height_px: u32, pixels_per_dp: f64) -> Sky {
        Sky::new(
            golden_core(),
            width_px,
            height_px,
            pixels_per_dp,
            utc_at(0),
            crate::DEFAULT_OBSERVER,
        )
    }

    fn observer_at(latitude_deg: f64, longitude_east_deg: f64) -> astro::Observer {
        astro::Observer {
            latitude_rad: latitude_deg.to_radians(),
            longitude_east_rad: longitude_east_deg.to_radians(),
        }
    }

    fn draw_at(sky: &mut Sky, now_ns: u64) -> bool {
        sky.frame(now_ns, utc_at(now_ns)).is_some()
    }

    fn deadline_after(sky: &Sky, now_ns: u64) -> f64 {
        let Some(deadline_ns) = sky.next_frame_ns() else {
            panic!("no deadline");
        };
        (deadline_ns - now_ns) as f64 / 1e9
    }

    fn phone() -> Sky {
        sky(1080, 2400, 2.625)
    }

    fn assert_near(actual: [f64; 2], expected: [f64; 2], tolerance: f64) {
        assert!(
            (actual[0] - expected[0]).abs() <= tolerance
                && (actual[1] - expected[1]).abs() <= tolerance,
            "{actual:?} is not within {tolerance} of {expected:?}"
        );
    }

    fn drag(sky: &mut Sky, from: [f64; 2], to: [f64; 2]) {
        sky.handle(Command::DragStart {
            x_px: from[0],
            y_px: from[1],
        });
        sky.handle(Command::DragTo {
            x_px: to[0],
            y_px: to[1],
        });
    }

    #[test]
    fn frame_places_the_bodies() {
        let mut sky = phone();
        let Some(draw) = sky.frame(0, utc_at(0)) else {
            panic!("the first frame did not draw");
        };
        let [x, y, z] = draw.bodies[0].direction.map(f64::from);
        assert!(
            (x + 1.0).abs() <= 1e-4 && y.abs() <= 1e-4 && z.abs() <= 1e-4,
            "{:?}",
            draw.bodies[0]
        );
    }

    #[test]
    fn frame_reuses_its_draw_list() {
        let mut sky = phone();
        let Some(draw) = sky.frame(0, utc_at(0)) else {
            panic!("the first frame did not draw");
        };
        let [pointer, capacity] = [draw.bodies.as_ptr() as usize, draw.bodies.capacity()];
        drag(&mut sky, [540.0, 1200.0], [440.0, 1200.0]);
        let Some(draw) = sky.frame(FRAME_NS, utc_at(FRAME_NS)) else {
            panic!("the drag did not draw");
        };
        assert_eq!(draw.bodies.as_ptr() as usize, pointer);
        assert_eq!(draw.bodies.capacity(), capacity);
        assert_eq!(draw.bodies.len(), BODY_COUNT);
    }

    #[test]
    fn idle_sky_draws_only_at_deadlines() {
        let mut sky = phone();
        let mut draws = 0;
        for index in 0..=60_000_000_000 / FRAME_NS {
            if draw_at(&mut sky, index * FRAME_NS) {
                draws += 1;
            }
            assert!(!sky.is_animating());
        }
        assert!((11..=13).contains(&draws), "{draws} draws in 60 s");
    }

    #[test]
    fn tick_interval_matches_hand_values() {
        for (fov_deg, expected_s) in [(90.0_f64, 5.2104), (1.0, 0.1108), (180.0, 3.6602)] {
            let mut sky = phone();
            sky.fov_rad = fov_deg.to_radians();
            let Some(interval_ns) = sky.tick_interval_ns() else {
                panic!("no interval at {fov_deg}°");
            };
            let interval_s = interval_ns as f64 / 1e9;
            assert!(
                (interval_s - expected_s).abs() <= 1e-3,
                "{interval_s} s at {fov_deg}°"
            );
        }
        let Some(interval_ns) = sky(64, 64, 1.0).tick_interval_ns() else {
            panic!("no interval on the small surface");
        };
        assert!(
            (interval_ns as f64 / 1e9 - 132.2).abs() <= 0.1,
            "{interval_ns}"
        );
    }

    #[test]
    fn camera_follows_the_clock() {
        let mut sky = phone();
        let Some(first) = sky.frame(0, utc_at(0)).map(|draw| draw.camera) else {
            panic!("the first frame did not draw");
        };
        let Some(tick_ns) = sky.next_frame_ns() else {
            panic!("no deadline");
        };
        let Some(ticked) = sky.frame(tick_ns, utc_at(tick_ns)).map(|draw| draw.camera) else {
            panic!("the tick did not draw");
        };
        let expected = render::Camera {
            world_to_view: multiply(
                world_to_view(sky.azimuth_rad, sky.altitude_rad),
                astro::horizontal_from_icrs(utc_at(tick_ns), crate::DEFAULT_OBSERVER),
            )
            .map(|row| row.map(to_f32)),
            fov_rad: to_f32(sky.fov_rad),
            zenith_view: world_to_view(sky.azimuth_rad, sky.altitude_rad).map(|row| to_f32(row[2])),
        };
        assert_eq!(ticked, expected);
        let hour_ns = tick_ns + 3_600_000_000_000;
        let Some(later) = sky.frame(hour_ns, utc_at(hour_ns)).map(|draw| draw.camera) else {
            panic!("an hour later did not draw");
        };
        let image_of_x = |camera: render::Camera| camera.world_to_view.map(|row| f64::from(row[0]));
        let [a, b] = [image_of_x(first), image_of_x(later)];
        let angle_deg = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2])
            .acos()
            .to_degrees();
        assert!((angle_deg - 15.04).abs() <= 0.1, "{angle_deg}°");
    }

    #[test]
    fn ticks_move_no_point_more_than_half_a_pixel() {
        for fov_deg in [90.0_f64, 1.0, 180.0] {
            let mut sky = phone();
            sky.fov_rad = fov_deg.to_radians();
            let Some(interval_ns) = sky.tick_interval_ns() else {
                panic!("no interval at {fov_deg}°");
            };
            let before = astro::horizontal_from_icrs(utc_at(0), crate::DEFAULT_OBSERVER);
            let after = astro::horizontal_from_icrs(utc_at(interval_ns), crate::DEFAULT_OBSERVER);
            let mut largest_px = 0.0_f64;
            for row in 0..=8 {
                for column in 0..=8 {
                    let pixel = [
                        f64::from(column) * 1080.0 / 8.0,
                        f64::from(row) * 2400.0 / 8.0,
                    ];
                    let Some(world) = sky.unproject(pixel) else {
                        panic!("{pixel:?} did not unproject");
                    };
                    let icrs = view_to_world(&before, world);
                    let moved =
                        after.map(|row| row[0] * icrs[0] + row[1] * icrs[1] + row[2] * icrs[2]);
                    let Some(moved_px) = sky.project(moved) else {
                        panic!("{pixel:?} did not project after the tick at {fov_deg}°");
                    };
                    largest_px =
                        largest_px.max((moved_px[0] - pixel[0]).hypot(moved_px[1] - pixel[1]));
                }
            }
            assert!(
                (0.05..=0.5 + 1e-3).contains(&largest_px),
                "{largest_px} px at {fov_deg}°"
            );
        }
    }

    #[test]
    fn zooming_in_shortens_the_deadline() {
        let mut sky = phone();
        assert!(draw_at(&mut sky, 0));
        assert!((deadline_after(&sky, 0) - 5.2104).abs() <= 1e-3);
        sky.handle(Command::Zoom { scale: 90.0 });
        assert!(draw_at(&mut sky, FRAME_NS));
        assert!(deadline_after(&sky, FRAME_NS) <= 0.111);
    }

    #[test]
    fn late_frame_draws_once_and_sets_a_fresh_deadline() {
        let mut sky = phone();
        assert!(draw_at(&mut sky, 0));
        let late_ns = 100_000_000_000;
        assert!(draw_at(&mut sky, late_ns));
        assert!(!draw_at(&mut sky, late_ns + FRAME_NS));
        assert!((deadline_after(&sky, late_ns) - 5.2104).abs() <= 1e-3);
    }

    #[test]
    fn zero_viewport_has_no_deadline() {
        let mut sky = phone();
        assert!(draw_at(&mut sky, 0));
        sky.handle(Command::Resize {
            width_px: 0,
            height_px: 0,
            pixels_per_dp: 2.625,
        });
        assert!(draw_at(&mut sky, FRAME_NS));
        assert_eq!(sky.next_frame_ns(), None);
        for index in 2..=601 {
            assert!(!draw_at(&mut sky, index * FRAME_NS));
        }
    }

    #[test]
    fn gesture_frame_resets_the_deadline() {
        let mut sky = phone();
        assert!(draw_at(&mut sky, 0));
        drag(&mut sky, [540.0, 1200.0], [600.0, 1200.0]);
        let drag_ns = 2_000_000_000;
        assert!(draw_at(&mut sky, drag_ns));
        assert!((deadline_after(&sky, drag_ns) - 5.2104).abs() <= 1e-3);
    }

    #[test]
    fn projection_matches_renderer_convention() {
        let mut sky = sky(64, 64, 1.0);
        sky.azimuth_rad = 0.0;
        sky.altitude_rad = 0.0;
        sky.fov_rad = FRAC_PI_2;
        let angle_rad = 20.0_f64.to_radians();
        let cases = [
            ([1.0, 0.0, 0.0], [32.0, 32.0]),
            ([angle_rad.cos(), -angle_rad.sin(), 0.0], [45.622, 32.0]),
            ([angle_rad.cos(), angle_rad.sin(), 0.0], [18.378, 32.0]),
            ([angle_rad.cos(), 0.0, angle_rad.sin()], [32.0, 18.378]),
        ];
        for (world, expected_px) in cases {
            let Some(actual_px) = sky.project(world) else {
                panic!("{world:?} did not project");
            };
            assert_near(actual_px, expected_px, 1e-3);
        }
        let scale = 32.0 / (PI / 8.0).tan();
        let offset_px = (angle_rad / 2.0).tan() * scale;
        let Some(east_px) = sky.project(cases[1].0) else {
            panic!("east did not project");
        };
        assert_near(east_px, [32.0 + offset_px, 32.0], 1e-6);
    }

    #[test]
    fn landscape_projection_uses_the_shorter_side() {
        let mut sky = sky(128, 64, 1.0);
        sky.azimuth_rad = 0.0;
        sky.altitude_rad = 0.0;
        sky.fov_rad = FRAC_PI_2;
        let angle_rad = 20.0_f64.to_radians();
        let east = [angle_rad.cos(), -angle_rad.sin(), 0.0];
        let expected_px = [
            64.0 + 32.0 * (angle_rad / 2.0).tan() / (PI / 8.0).tan(),
            32.0,
        ];
        let Some(actual_px) = sky.project(east) else {
            panic!("east did not project");
        };
        assert_near(actual_px, expected_px, 1e-6);
        let Some(world) = sky.unproject(expected_px) else {
            panic!("east did not unproject");
        };
        for axis in 0..3 {
            assert!((world[axis] - east[axis]).abs() < 1e-9, "{world:?}");
        }
    }

    #[test]
    fn drag_end_without_drag_does_not_glide() {
        let mut sky = phone();
        sky.handle(Command::Resize {
            width_px: 0,
            height_px: 0,
            pixels_per_dp: 2.625,
        });
        sky.handle(Command::DragStart {
            x_px: 540.0,
            y_px: 1200.0,
        });
        sky.handle(Command::DragEnd {
            velocity_x_px_per_s: 3000.0,
            velocity_y_px_per_s: 0.0,
        });
        assert!(!sky.is_animating());
    }

    #[test]
    fn unproject_inverts_project() {
        let sky = phone();
        for row in 0..9 {
            for column in 0..9 {
                let pixel = [
                    (f64::from(column) + 0.5) * 1080.0 / 9.0,
                    (f64::from(row) + 0.5) * 2400.0 / 9.0,
                ];
                let Some(world) = sky.unproject(pixel) else {
                    panic!("{pixel:?} did not unproject");
                };
                let Some(back) = sky.project(world) else {
                    panic!("{pixel:?} did not project back");
                };
                assert_near(back, pixel, 1e-6);
            }
        }
    }

    #[test]
    fn drag_keeps_anchor_under_finger() {
        let start = [540.0, 1200.0];
        for end in [
            [900.0, 1200.0],
            [540.0, 600.0],
            [100.0, 1700.0],
            [1000.0, 300.0],
        ] {
            let mut sky = phone();
            assert!(sky.frame(0, utc_at(0)).is_some());
            let Some(anchor) = sky.unproject(start) else {
                panic!("the start did not unproject");
            };
            drag(&mut sky, start, end);
            let Some(actual) = sky.project(anchor) else {
                panic!("the anchor went behind the camera for {end:?}");
            };
            assert_near(actual, end, 0.01);
            assert!(sky.frame(FRAME_NS, utc_at(FRAME_NS)).is_some());
            assert_eq!(sky.frame(2 * FRAME_NS, utc_at(2 * FRAME_NS)), None);
        }
    }

    #[test]
    fn dragging_past_the_zenith_keeps_altitude_in_range() {
        let mut sky = phone();
        sky.altitude_rad = 80.0_f64.to_radians();
        sky.handle(Command::DragStart {
            x_px: 540.0,
            y_px: 1200.0,
        });
        for step in 1..=50 {
            sky.handle(Command::DragTo {
                x_px: 540.0,
                y_px: 1200.0 + 100.0 * f64::from(step),
            });
            assert!(sky.altitude_rad.abs() <= FRAC_PI_2, "{}", sky.altitude_rad);
            let camera = sky.camera();
            assert!(camera.fov_rad.is_finite());
            assert!(
                camera
                    .world_to_view
                    .iter()
                    .flatten()
                    .all(|value| value.is_finite())
            );
        }
        assert!(
            (sky.altitude_rad - FRAC_PI_2).abs() < 1e-9,
            "{}",
            sky.altitude_rad
        );
    }

    #[test]
    fn zoom_clamps_field_of_view() {
        let mut sky = phone();
        sky.handle(Command::Zoom { scale: 1e6 });
        assert!((sky.fov_rad - 1.0_f64.to_radians()).abs() < 1e-12);
        sky.handle(Command::Zoom { scale: 1e-6 });
        assert!((sky.fov_rad - PI).abs() < 1e-12);
    }

    #[test]
    fn pinch_keeps_focus_point_fixed() {
        let mut sky = phone();
        let focus = [300.0, 500.0];
        let Some(anchor) = sky.unproject(focus) else {
            panic!("the focus did not unproject");
        };
        sky.handle(Command::DragStart {
            x_px: focus[0],
            y_px: focus[1],
        });
        sky.handle(Command::Zoom { scale: 2.0 });
        sky.handle(Command::DragTo {
            x_px: focus[0],
            y_px: focus[1],
        });
        let Some(actual) = sky.project(anchor) else {
            panic!("the anchor went behind the camera");
        };
        assert_near(actual, focus, 0.01);
        assert!((sky.fov_rad - 45.0_f64.to_radians()).abs() < 1e-12);
    }

    #[test]
    fn fling_glides_then_stops() {
        let mut sky = phone();
        assert!(sky.frame(0, utc_at(0)).is_some());
        drag(&mut sky, [540.0, 1200.0], [640.0, 1200.0]);
        sky.handle(Command::DragEnd {
            velocity_x_px_per_s: 3000.0,
            velocity_y_px_per_s: 0.0,
        });
        let Some(world) = sky.unproject([740.0, 1200.0]) else {
            panic!("the probe did not unproject");
        };
        for index in 1..=3 {
            assert!(
                sky.frame(index * FRAME_NS, utc_at(index * FRAME_NS))
                    .is_some()
            );
        }
        let Some(moved) = sky.project(world) else {
            panic!("the probe went behind the camera");
        };
        assert!(moved[0] > 740.0 + 1.0, "{moved:?}");
        let mut stopped_at = None;
        for index in 4..=360 {
            let drew = sky
                .frame(index * FRAME_NS, utc_at(index * FRAME_NS))
                .is_some();
            match stopped_at {
                None if !sky.is_animating() => {
                    assert!(drew);
                    stopped_at = Some(index);
                }
                None => assert!(drew),
                Some(_) => assert!(!drew),
            }
        }
        let Some(stopped_at) = stopped_at else {
            panic!("the glide never stopped");
        };
        assert!(stopped_at * FRAME_NS <= 3_000_000_000);
    }

    #[test]
    fn glide_stops_on_time_at_any_frame_rate() {
        let stop_s = GLIDE_DECAY_S * (3000.0 / (GLIDE_STOP_DP_PER_S * 2.625)).ln();
        for frame_ns in [16_700_000, 300_000_000] {
            let mut sky = phone();
            assert!(sky.frame(0, utc_at(0)).is_some());
            drag(&mut sky, [540.0, 1200.0], [640.0, 1200.0]);
            sky.handle(Command::DragEnd {
                velocity_x_px_per_s: 3000.0,
                velocity_y_px_per_s: 0.0,
            });
            let mut now_ns = 0;
            while sky.is_animating() {
                now_ns += frame_ns;
                assert!(sky.frame(now_ns, utc_at(now_ns)).is_some());
                assert!(now_ns < 10_000_000_000, "the glide never stopped");
            }
            let stopped_s = now_ns as f64 / 1e9;
            let frame_s = frame_ns as f64 / 1e9;
            assert!(
                stopped_s >= stop_s && stopped_s <= stop_s + 2.0 * frame_s,
                "stopped at {stopped_s} s with {frame_s} s frames, expected {stop_s} s"
            );
        }
    }

    #[test]
    fn stall_finishes_the_glide_in_one_step() {
        let mut sky = phone();
        drag(&mut sky, [540.0, 1200.0], [640.0, 1200.0]);
        sky.handle(Command::DragEnd {
            velocity_x_px_per_s: 1000.0,
            velocity_y_px_per_s: 0.0,
        });
        let start_ns = 1_000_000_000;
        assert!(sky.frame(start_ns, utc_at(start_ns)).is_some());
        assert!(
            sky.frame(start_ns + FRAME_NS, utc_at(start_ns + FRAME_NS))
                .is_some()
        );
        let Some(glide) = sky.glide else {
            panic!("the glide stopped early");
        };
        let velocity_px_per_s = glide.velocity_px_per_s[0];
        let centre = [540.0, 1200.0];
        let Some(anchor) = sky.unproject(centre) else {
            panic!("the centre did not unproject");
        };
        let Some(camera) = sky
            .frame(
                start_ns + FRAME_NS + 10_000_000_000,
                utc_at(start_ns + FRAME_NS + 10_000_000_000),
            )
            .map(|draw| draw.camera)
        else {
            panic!("the glide did not draw");
        };
        assert!(
            camera
                .world_to_view
                .iter()
                .flatten()
                .all(|value| value.is_finite())
        );
        let Some(moved) = sky.project(anchor) else {
            panic!("the anchor went behind the camera");
        };
        let Some(pixels_per_unit) = sky.pixels_per_unit() else {
            panic!("the phone has no viewport");
        };
        let travel_px = velocity_px_per_s * GLIDE_DECAY_S * (1.0 - (-10.0 / GLIDE_DECAY_S).exp());
        let expected_x = centre[0] + pixels_per_unit * (travel_px / pixels_per_unit).tan();
        assert_near(moved, [expected_x, centre[1]], 0.01);
        assert!(!sky.is_animating());
    }

    #[test]
    fn large_glide_step_turns_by_the_integrated_angle() {
        let mut sky = phone();
        drag(&mut sky, [540.0, 1200.0], [640.0, 1200.0]);
        sky.handle(Command::DragEnd {
            velocity_x_px_per_s: 3000.0,
            velocity_y_px_per_s: 0.0,
        });
        assert!(draw_at(&mut sky, 0));
        let centre = [540.0, 1200.0];
        let Some(anchor) = sky.unproject(centre) else {
            panic!("the centre did not unproject");
        };
        assert!(draw_at(&mut sky, 300_000_000));
        let Some(pixels_per_unit) = sky.pixels_per_unit() else {
            panic!("the phone has no viewport");
        };
        let Some(moved) = sky.project(anchor) else {
            panic!("the anchor went behind the camera");
        };
        let turned_rad =
            2.0 * ((moved[0] - centre[0]).hypot(moved[1] - centre[1]) / pixels_per_unit).atan();
        let expected_rad =
            2.0 * 3000.0 * GLIDE_DECAY_S * (1.0 - (-0.3 / GLIDE_DECAY_S).exp()) / pixels_per_unit;
        assert!(
            (turned_rad - expected_rad).abs() <= 1e-4,
            "turned {}° instead of {}°",
            turned_rad.to_degrees(),
            expected_rad.to_degrees()
        );
    }

    #[test]
    fn glide_after_a_stall_turns_the_view_at_most_a_quarter_turn() {
        let mut sky = phone();
        drag(&mut sky, [540.0, 1200.0], [640.0, 1200.0]);
        sky.handle(Command::DragEnd {
            velocity_x_px_per_s: 21_000.0,
            velocity_y_px_per_s: 0.0,
        });
        assert!(draw_at(&mut sky, 0));
        let centre = [540.0, 1200.0];
        let Some(before) = sky.unproject(centre) else {
            panic!("the centre did not unproject");
        };
        let Some(camera) = sky
            .frame(10_000_000_000, utc_at(10_000_000_000))
            .map(|draw| draw.camera)
        else {
            panic!("the glide did not draw");
        };
        assert!(
            camera
                .world_to_view
                .iter()
                .flatten()
                .all(|value| value.is_finite())
        );
        let Some(after) = sky.unproject(centre) else {
            panic!("the centre did not unproject");
        };
        let turned_deg = (before[0] * after[0] + before[1] * after[1] + before[2] * after[2])
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees();
        assert!(turned_deg <= 90.0 + 1e-6, "the view turned {turned_deg}°");
        assert!(!sky.is_animating());
    }

    #[test]
    fn zero_viewport_ignores_drags_and_zooms() {
        let mut sky = phone();
        let Some(before) = sky.frame(0, utc_at(0)).map(|draw| draw.camera) else {
            panic!("the first frame did not draw");
        };
        sky.handle(Command::Resize {
            width_px: 0,
            height_px: 0,
            pixels_per_dp: 2.625,
        });
        assert_eq!(sky.project([1.0, 0.0, 0.0]), None);
        assert_eq!(sky.unproject([0.0, 0.0]), None);
        drag(&mut sky, [540.0, 1200.0], [900.0, 300.0]);
        sky.handle(Command::Zoom { scale: 3.0 });
        assert_eq!(sky.camera(), before);
        sky.handle(Command::Resize {
            width_px: 1080,
            height_px: 2400,
            pixels_per_dp: 2.625,
        });
        assert_eq!(
            sky.frame(FRAME_NS, utc_at(0)).map(|draw| draw.camera),
            Some(before)
        );
    }

    #[test]
    fn celestial_pole_sits_at_centre_when_facing_north() {
        let mut sky = phone();
        sky.azimuth_rad = 0.0;
        sky.altitude_rad = 51.4769_f64.to_radians();
        sky.fov_rad = FRAC_PI_2;
        let Some(pixels_per_unit) = sky.pixels_per_unit() else {
            panic!("the phone has no viewport");
        };
        let [x, y, z] = sky.camera().world_to_view.map(|row| f64::from(row[2]));
        assert!(z < 0.0, "the pole is behind the camera");
        let offset_px = pixels_per_unit * x.hypot(y) / (1.0 - z);
        let offset_rad = 2.0 * (offset_px / pixels_per_unit).atan();
        assert!(
            offset_px <= 7.0,
            "the pole is {offset_px} px from the centre"
        );
        assert!(
            offset_rad <= 0.5_f64.to_radians(),
            "the pole is {offset_rad} rad from the centre"
        );
    }

    #[test]
    fn camera_zenith_points_up_the_screen() {
        let zenith_view = phone().camera().zenith_view;
        for (actual, expected) in zenith_view.into_iter().zip([0.0, 0.866_025, -0.5]) {
            assert!(
                (f64::from(actual) - expected).abs() <= 1e-6,
                "{zenith_view:?}"
            );
        }
    }

    #[test]
    fn set_observer_redraws_for_the_new_place() {
        let mut sky = phone();
        assert!(draw_at(&mut sky, 0));
        assert!(!draw_at(&mut sky, FRAME_NS));
        let sydney = observer_at(-33.867, 151.217);
        sky.handle(Command::SetObserver { observer: sydney });
        let now_ns = 2 * FRAME_NS;
        let Some(camera) = sky.frame(now_ns, utc_at(now_ns)).map(|draw| draw.camera) else {
            panic!("the new place did not draw");
        };
        let mut fresh = Sky::new(golden_core(), 1080, 2400, 2.625, utc_at(now_ns), sydney);
        let Some(expected) = fresh.frame(now_ns, utc_at(now_ns)).map(|draw| draw.camera) else {
            panic!("the fresh sky did not draw");
        };
        for (actual, expected) in camera
            .world_to_view
            .iter()
            .flatten()
            .zip(expected.world_to_view.iter().flatten())
        {
            assert!(
                (actual - expected).abs() <= 1e-6,
                "{camera:?} != {expected:?}"
            );
        }
    }

    #[test]
    fn poles_and_date_line_give_a_finite_sky() {
        for (latitude_deg, longitude_east_deg) in [
            (90.0, 0.0),
            (-90.0, 0.0),
            (0.0, 180.0),
            (0.0, -180.0),
            (89.9999, -179.9999),
        ] {
            let mut sky = phone();
            sky.handle(Command::SetObserver {
                observer: observer_at(latitude_deg, longitude_east_deg),
            });
            let Some(draw) = sky.frame(0, utc_at(0)) else {
                panic!("({latitude_deg}, {longitude_east_deg}) did not draw");
            };
            assert!(
                draw.camera
                    .world_to_view
                    .iter()
                    .flatten()
                    .chain(&draw.camera.zenith_view)
                    .chain(draw.bodies.iter().flat_map(|point| &point.direction))
                    .all(|value| value.is_finite()),
                "({latitude_deg}, {longitude_east_deg}) gave {draw:?}"
            );
        }
    }

    const TAP_NS: u64 = 961_200_000_000_000;

    fn sky_at_the_tap() -> Sky {
        let mut sky = phone();
        assert!(draw_at(&mut sky, TAP_NS));
        sky
    }

    fn sirius(sky: &Sky) -> [f64; 3] {
        let Some(direction) = sky.core().star_direction(0) else {
            panic!("core index 0 has no direction");
        };
        direction
    }

    fn tap_beside_sirius(sky: &mut Sky, offset_dp: f64) {
        tap_beside(sky, sirius(sky), offset_dp);
    }

    fn tap_beside(sky: &mut Sky, icrs: [f64; 3], offset_dp: f64) {
        let Some([x_px, y_px]) = sky.project(rotate(sky.horizontal_from_icrs, icrs)) else {
            panic!("{icrs:?} did not project");
        };
        sky.handle(Command::Select {
            x_px: x_px + offset_dp * sky.pixels_per_dp,
            y_px,
        });
    }

    fn selected_star(sky: &Sky) -> Selected {
        let Some(selected) = sky.selected() else {
            panic!("nothing is selected");
        };
        assert_eq!(selected.target, Target::Star(0));
        selected
    }

    #[test]
    fn tap_selects_the_star_under_the_finger() {
        let mut sky = sky_at_the_tap();
        tap_beside_sirius(&mut sky, 10.0);
        let selected = selected_star(&sky);
        assert!((selected.v_mag + 1.46).abs() <= 1e-3, "{selected:?}");
        let direction = sirius(&sky);
        let h = sky
            .horizontal_from_icrs
            .map(|row| (0..3).map(|axis| row[axis] * direction[axis]).sum::<f64>());
        assert!(
            h[2] > 0.0
                && (selected.altitude_rad - h[2].asin()).abs() <= 1e-9
                && (selected.azimuth_rad - (-h[1]).atan2(h[0]).rem_euclid(TAU)).abs() <= 1e-9,
            "{selected:?}"
        );
    }

    #[test]
    fn tap_selects_the_body_under_the_finger() {
        let mut sky = sky_at_the_tap();
        let Some(jupiter) = sky.places[4] else {
            panic!("Jupiter has no place");
        };
        tap_beside(&mut sky, jupiter.direction, 0.0);
        let Some(selected) = sky.selected() else {
            panic!("nothing is selected");
        };
        assert_eq!(selected.target, Target::Body(astro::Body::Jupiter));
        assert!(
            (selected.v_mag - jupiter.v_mag).abs() <= 1e-12 && selected.altitude_rad > 0.0,
            "{selected:?}"
        );
    }

    #[test]
    fn selection_follows_the_clock() {
        let mut sky = sky_at_the_tap();
        tap_beside_sirius(&mut sky, 10.0);
        let before_rad = selected_star(&sky).altitude_rad;
        assert!(draw_at(&mut sky, TAP_NS + 60_000_000_000));
        let moved_deg = (selected_star(&sky).altitude_rad - before_rad)
            .to_degrees()
            .abs();
        assert!((0.05..=0.3).contains(&moved_deg), "moved {moved_deg}°");
        assert!(draw_at(&mut sky, TAP_NS + 8 * 3_600_000_000_000));
        let set = selected_star(&sky);
        assert!(set.altitude_rad < 0.0, "{set:?}");
    }

    #[test]
    fn tap_on_empty_sky_clears_the_selection() {
        let mut sky = sky_at_the_tap();
        tap_beside_sirius(&mut sky, 10.0);
        selected_star(&sky);
        tap_beside_sirius(&mut sky, 200.0);
        assert_eq!(sky.selected(), None);
    }

    #[test]
    fn ground_and_off_screen_taps_select_nothing() {
        let mut sky = sky_at_the_tap();
        tap_beside_sirius(&mut sky, 10.0);
        selected_star(&sky);
        sky.handle(Command::Select {
            x_px: -100.0,
            y_px: -100.0,
        });
        assert_eq!(sky.selected(), None);
        tap_beside_sirius(&mut sky, 10.0);
        selected_star(&sky);
        sky.azimuth_rad = PI;
        sky.altitude_rad = (-51.5_f64).to_radians();
        sky.handle(Command::Select {
            x_px: 540.0,
            y_px: 1200.0,
        });
        assert_eq!(sky.selected(), None);
    }

    #[test]
    fn select_redraws() {
        let mut sky = sky_at_the_tap();
        assert!(!draw_at(&mut sky, TAP_NS + FRAME_NS));
        sky.handle(Command::Select {
            x_px: 540.0,
            y_px: 1200.0,
        });
        assert!(draw_at(&mut sky, TAP_NS + 2 * FRAME_NS));
    }
}
