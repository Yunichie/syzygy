use std::cell::Cell;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

use astro::{multiply, rotate};

use crate::pointing::{angle_between, turn_towards};
use crate::to_f32;

const MIN_FOV_RAD: f64 = PI / 3600.0;
const MAX_FOV_RAD: f64 = PI;
pub(crate) const GLIDE_DECAY_S: f64 = 0.35;
pub(crate) const GLIDE_STOP_DP_PER_S: f64 = 20.0;
const FASTEST_GLIDE_RAD_PER_S: f64 = FRAC_PI_2 / GLIDE_DECAY_S;
const DRAG_TURNS_PER_FINGER_TURN: f64 = 4.0;
const FINGER_STEP_S: f64 = 1e-6;
const TURN_S: f64 = 0.8;
const ZOOM_S: f64 = 1.2;
const CLOSE_FOV_RAD: f64 = PI / 18.0;
const POINT_DECAY_S: f64 = 0.08;
const POINT_STOP_PX: f64 = 0.5;
const POINT_STILL_RAD: f64 = PI / 1800.0;

#[derive(Clone, Copy, Debug)]
enum Motion {
    Still,
    Drag {
        anchor: [f64; 3],
        finger_px: [f64; 2],
    },
    Glide {
        rate_rad_per_s: [f64; 2],
        last_ns: Option<u64>,
    },
    Turn {
        start_ns: Option<u64>,
        eased: f64,
        animated: bool,
        then_fov_rad: Option<f64>,
    },
    Zoom {
        start_ns: Option<u64>,
        eased: f64,
        animated: bool,
        to_fov_rad: f64,
    },
    Point {
        target: [[f64; 3]; 3],
        last_ns: Option<u64>,
        settled: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    width_px: u32,
    height_px: u32,
    azimuth_rad: f64,
    altitude_rad: f64,
    roll_rad: f64,
    fov_rad: f64,
}

#[derive(Clone, Copy, Debug)]
struct Projection {
    of: Pose,
    view_from_horizontal: [[f64; 3]; 3],
    pixels_per_unit: Option<f64>,
}

#[derive(Debug)]
pub(crate) struct Camera {
    pub width_px: u32,
    pub height_px: u32,
    pub pixels_per_dp: f64,
    pub azimuth_rad: f64,
    pub altitude_rad: f64,
    pub roll_rad: f64,
    pub fov_rad: f64,
    motion: Motion,
    held_px: Option<[f64; 2]>,
    projection: Cell<Option<Projection>>,
}

impl Camera {
    pub(crate) fn new(width_px: u32, height_px: u32, pixels_per_dp: f64) -> Self {
        Self {
            width_px,
            height_px,
            pixels_per_dp,
            azimuth_rad: PI,
            altitude_rad: PI / 6.0,
            roll_rad: 0.0,
            fov_rad: FRAC_PI_2,
            motion: Motion::Still,
            held_px: None,
            projection: Cell::new(None),
        }
    }

    pub(crate) fn drag_start(&mut self, finger_px: [f64; 2]) {
        if let Motion::Point { .. } = self.motion {
            return;
        }
        self.roll_rad = 0.0;
        if let Some(anchor) = self.unproject(finger_px) {
            self.motion = Motion::Drag { anchor, finger_px };
            self.held_px = None;
        }
    }

    pub(crate) fn drag_to(&mut self, finger_px: [f64; 2]) -> bool {
        let Motion::Drag {
            anchor,
            finger_px: from_px,
        } = self.motion
        else {
            return false;
        };
        self.motion = Motion::Drag { anchor, finger_px };
        let before_rad = self.azimuth_rad;
        if !self.solve(anchor, finger_px) {
            return false;
        }
        if (self.fov_rad > FRAC_PI_2 || self.altitude_rad.abs() >= FRAC_PI_2)
            && let Some(px_per_rad) = self.centre_px_per_rad()
        {
            let moved_px = (finger_px[0] - from_px[0]).hypot(finger_px[1] - from_px[1]);
            let most_rad = DRAG_TURNS_PER_FINGER_TURN * moved_px / px_per_rad;
            let turn_rad = shortest_turn_rad(self.azimuth_rad - before_rad);
            if turn_rad.abs() > most_rad {
                self.azimuth_rad =
                    (before_rad + turn_rad.clamp(-most_rad, most_rad)).rem_euclid(TAU);
                self.drag_start(finger_px);
            }
        }
        true
    }

    pub(crate) fn drag_end(&mut self, velocity_px_per_s: [f64; 2]) {
        let Motion::Drag { anchor, finger_px } = self.motion else {
            return;
        };
        self.motion = Motion::Still;
        if velocity_px_per_s[0].hypot(velocity_px_per_s[1]) <= 0.0 {
            return;
        }
        let ahead_px = [0, 1].map(|axis| finger_px[axis] + velocity_px_per_s[axis] * FINGER_STEP_S);
        self.solve(anchor, ahead_px);
        let ahead_rad = [self.azimuth_rad, self.altitude_rad];
        self.solve(anchor, finger_px);
        let azimuth_rate = shortest_turn_rad(ahead_rad[0] - self.azimuth_rad) / FINGER_STEP_S;
        let altitude_rate = (ahead_rad[1] - self.altitude_rad) / FINGER_STEP_S;
        let [to_nadir, to_zenith] =
            [-FRAC_PI_2, FRAC_PI_2].map(|pole| (pole - self.altitude_rad) / GLIDE_DECAY_S);
        self.motion = Motion::Glide {
            rate_rad_per_s: [azimuth_rate, altitude_rate.clamp(to_nadir, to_zenith)]
                .map(|rate| rate.clamp(-FASTEST_GLIDE_RAD_PER_S, FASTEST_GLIDE_RAD_PER_S)),
            last_ns: None,
        };
    }

    pub(crate) fn zoom(&mut self, scale: f64) -> bool {
        if self.pixels_per_unit().is_none() {
            return false;
        }
        self.fov_rad = (self.fov_rad / scale).clamp(MIN_FOV_RAD, MAX_FOV_RAD);
        self.held_px = None;
        if let Motion::Drag { anchor, finger_px } = self.motion {
            self.solve(anchor, finger_px);
        }
        true
    }

    pub(crate) fn is_gliding(&self) -> bool {
        matches!(self.motion, Motion::Glide { .. })
    }

    pub(crate) fn step_glide(&mut self, now_ns: u64) -> bool {
        let Motion::Glide {
            rate_rad_per_s,
            last_ns,
        } = self.motion
        else {
            return false;
        };
        let dt_s = now_ns.saturating_sub(last_ns.unwrap_or(now_ns)) as f64 / 1e9;
        let decay = (-dt_s / GLIDE_DECAY_S).exp();
        self.follow(rate_rad_per_s.map(|rate| rate * GLIDE_DECAY_S * (1.0 - decay)));
        let rate_rad_per_s = rate_rad_per_s.map(|rate| rate * decay);
        let speed_px_per_s = self.centre_px_per_rad().map_or(0.0, |px_per_rad| {
            rate_rad_per_s[0].hypot(rate_rad_per_s[1]) * px_per_rad
        });
        self.motion = if speed_px_per_s >= GLIDE_STOP_DP_PER_S * self.pixels_per_dp {
            Motion::Glide {
                rate_rad_per_s,
                last_ns: Some(now_ns),
            }
        } else {
            Motion::Still
        };
        true
    }

    pub(crate) fn start_turn(&mut self, animated: bool, then_fov_rad: Option<f64>) {
        self.motion = Motion::Turn {
            start_ns: None,
            eased: 0.0,
            animated,
            then_fov_rad,
        };
    }

    pub(crate) fn start_zoom(&mut self, animated: bool, to_fov_rad: f64) {
        self.motion = Motion::Zoom {
            start_ns: None,
            eased: 0.0,
            animated,
            to_fov_rad: to_fov_rad.clamp(MIN_FOV_RAD, MAX_FOV_RAD),
        };
        self.held_px = None;
    }

    pub(crate) fn point(&mut self, target: [[f64; 3]; 3]) {
        let mut last_ns = None;
        if let Motion::Point {
            target: accepted,
            last_ns: stepped_ns,
            settled,
        } = self.motion
        {
            if angle_between(&accepted, &target) < POINT_STILL_RAD {
                return;
            }
            last_ns = stepped_ns.filter(|_| !settled);
        }
        self.motion = Motion::Point {
            target,
            last_ns,
            settled: false,
        };
    }

    pub(crate) fn stop_pointing(&mut self, animated: bool) {
        if let Motion::Point { .. } = self.motion {
            self.start_zoom(animated, self.fov_rad);
        }
    }

    pub(crate) fn step_point(&mut self, now_ns: u64) {
        let Motion::Point {
            target,
            last_ns,
            settled: false,
        } = self.motion
        else {
            return;
        };
        let dt_s = now_ns.saturating_sub(last_ns.unwrap_or(now_ns)) as f64 / 1e9;
        let left = (-dt_s / POINT_DECAY_S).exp();
        let view = self.view_from_horizontal();
        let left_px = self
            .fastest_px_per_rad()
            .map_or(0.0, |px| px * left * angle_between(&view, &target));
        let settled = left_px < POINT_STOP_PX;
        let share = if settled { 1.0 } else { 1.0 - left };
        [self.azimuth_rad, self.altitude_rad, self.roll_rad] =
            angles_from_view(&turn_towards(&view, &target, share));
        self.azimuth_rad = self.azimuth_rad.rem_euclid(TAU);
        self.motion = Motion::Point {
            target,
            last_ns: Some(now_ns),
            settled,
        };
    }

    pub(crate) fn is_travelling(&self) -> bool {
        matches!(
            self.motion,
            Motion::Turn { .. } | Motion::Zoom { .. } | Motion::Point { settled: false, .. }
        )
    }

    pub(crate) fn is_dragged(&self) -> bool {
        matches!(self.motion, Motion::Drag { .. })
    }

    pub(crate) fn is_close(&self) -> bool {
        self.fov_rad < CLOSE_FOV_RAD
    }

    pub(crate) fn hold(&mut self, object: Option<[f64; 3]>) {
        let holds = match self.motion {
            Motion::Zoom { to_fov_rad, .. } => to_fov_rad < CLOSE_FOV_RAD,
            _ => false,
        };
        let level = self.roll_rad.abs() <= 0.0;
        let Some(object) = object.filter(|_| holds && level) else {
            self.held_px = None;
            return;
        };
        if let Some(held_px) = self.held_px {
            self.solve(object, held_px);
        } else {
            self.held_px = self.project(object);
        }
    }

    pub(crate) fn keep_on(&mut self, [azimuth_rad, altitude_rad]: [f64; 2]) {
        if let Motion::Still | Motion::Zoom { .. } = self.motion {
            self.azimuth_rad = azimuth_rad;
            self.altitude_rad = altitude_rad;
        }
    }

    fn follow(&mut self, [azimuth_rad, altitude_rad]: [f64; 2]) {
        self.azimuth_rad = (self.azimuth_rad + azimuth_rad).rem_euclid(TAU);
        self.altitude_rad = (self.altitude_rad + altitude_rad).clamp(-FRAC_PI_2, FRAC_PI_2);
    }

    pub(crate) fn step_turn(
        &mut self,
        now_ns: u64,
        target_rad: Option<[f64; 2]>,
        is_target_travelling: bool,
    ) {
        let Motion::Turn {
            start_ns,
            eased: eased_before,
            animated,
            then_fov_rad,
        } = self.motion
        else {
            return;
        };
        let Some([azimuth_rad, altitude_rad]) = target_rad else {
            self.roll_rad = 0.0;
            self.motion = Motion::Still;
            return;
        };
        let start_ns = start_ns.unwrap_or(now_ns);
        let eased = eased(start_ns, now_ns, TURN_S);
        if eased >= 1.0 || !animated {
            self.azimuth_rad = azimuth_rad;
            self.altitude_rad = altitude_rad;
            self.roll_rad = 0.0;
            if is_target_travelling && animated {
                return;
            }
            self.motion = Motion::Still;
            if let Some(to_fov_rad) = then_fov_rad {
                self.start_zoom(animated, to_fov_rad);
            }
            return;
        }
        let share = (eased - eased_before) / (1.0 - eased_before);
        let sweep_rad = shortest_turn_rad(azimuth_rad - self.azimuth_rad);
        self.azimuth_rad = (self.azimuth_rad + share * sweep_rad).rem_euclid(TAU);
        self.altitude_rad += share * (altitude_rad - self.altitude_rad);
        self.roll_rad -= share * self.roll_rad;
        self.motion = Motion::Turn {
            start_ns: Some(start_ns),
            eased,
            animated,
            then_fov_rad,
        };
    }

    pub(crate) fn step_zoom(&mut self, now_ns: u64) {
        let Motion::Zoom {
            start_ns,
            eased: eased_before,
            animated,
            to_fov_rad,
        } = self.motion
        else {
            return;
        };
        let start_ns = start_ns.unwrap_or(now_ns);
        let eased = eased(start_ns, now_ns, ZOOM_S);
        if eased >= 1.0 || !animated {
            self.fov_rad = to_fov_rad;
            self.roll_rad = 0.0;
            self.motion = Motion::Still;
        } else {
            let share = (eased - eased_before) / (1.0 - eased_before);
            self.fov_rad *= (to_fov_rad / self.fov_rad).powf(share);
            self.roll_rad -= share * self.roll_rad;
            self.motion = Motion::Zoom {
                start_ns: Some(start_ns),
                eased,
                animated,
                to_fov_rad,
            };
        }
    }

    fn solve(&mut self, anchor: [f64; 3], finger_px: [f64; 2]) -> bool {
        let Some(view) = self.view_direction(finger_px) else {
            return false;
        };
        let radius = view[1].hypot(view[2]);
        let phase_rad = view[2].atan2(view[1]);
        if radius > 0.0 && anchor[2].abs() <= radius {
            let half_rad = (anchor[2] / radius).acos();
            let current_rad = self.altitude_rad;
            let offset_from_current = |root_rad: f64| shortest_turn_rad(root_rad - current_rad);
            let mut offset_rad = offset_from_current(half_rad - phase_rad);
            let other_rad = offset_from_current(-half_rad - phase_rad);
            if other_rad.abs() < offset_rad.abs() {
                offset_rad = other_rad;
            }
            self.altitude_rad = current_rad + offset_rad;
        }
        self.altitude_rad = self.altitude_rad.clamp(-FRAC_PI_2, FRAC_PI_2);
        let horizontal = rotate_back(&view_from_horizontal(0.0, self.altitude_rad, 0.0), view);
        self.azimuth_rad = (azimuth_rad(anchor) - azimuth_rad(horizontal)).rem_euclid(TAU);
        true
    }

    fn projection(&self) -> Projection {
        let of = Pose {
            width_px: self.width_px,
            height_px: self.height_px,
            azimuth_rad: self.azimuth_rad,
            altitude_rad: self.altitude_rad,
            roll_rad: self.roll_rad,
            fov_rad: self.fov_rad,
        };
        if let Some(known) = self.projection.get().filter(|known| known.of == of) {
            return known;
        }
        let shorter_px = self.width_px.min(self.height_px);
        let new = Projection {
            of,
            view_from_horizontal: view_from_horizontal(
                self.azimuth_rad,
                self.altitude_rad,
                self.roll_rad,
            ),
            pixels_per_unit: (shorter_px > 0)
                .then(|| f64::from(shorter_px) / 2.0 / (self.fov_rad / 4.0).tan()),
        };
        self.projection.set(Some(new));
        new
    }

    pub(crate) fn view_from_horizontal(&self) -> [[f64; 3]; 3] {
        self.projection().view_from_horizontal
    }

    pub(crate) fn to_render(&self, horizontal_from_icrs: [[f64; 3]; 3]) -> render::Camera {
        let view_from_horizontal = self.view_from_horizontal();
        render::Camera {
            view_from_icrs: multiply(view_from_horizontal, horizontal_from_icrs)
                .map(|row| row.map(to_f32)),
            fov_rad: to_f32(self.fov_rad),
            zenith_view: view_from_horizontal.map(|row| to_f32(row[2])),
        }
    }

    fn centre_px_per_rad(&self) -> Option<f64> {
        self.pixels_per_unit().map(|per_unit| per_unit / 2.0)
    }

    pub(crate) fn fastest_px_per_rad(&self) -> Option<f64> {
        self.px_per_rad_at([0.0, 0.0])
    }

    pub(crate) fn px_per_rad_at(&self, screen_px: [f64; 2]) -> Option<f64> {
        let pixels_per_unit = self.pixels_per_unit()?;
        let from_centre_px = (screen_px[0] - f64::from(self.width_px) / 2.0)
            .hypot(screen_px[1] - f64::from(self.height_px) / 2.0);
        Some(pixels_per_unit / 2.0 * (1.0 + (from_centre_px / pixels_per_unit).powi(2)))
    }

    pub(crate) fn pixels_per_unit(&self) -> Option<f64> {
        self.projection().pixels_per_unit
    }

    pub(crate) fn project(&self, horizontal: [f64; 3]) -> Option<[f64; 2]> {
        let projection = self.projection();
        let pixels_per_unit = projection.pixels_per_unit?;
        let [x, y, z] = rotate(projection.view_from_horizontal, horizontal);
        if z > 0.99 {
            return None;
        }
        Some([
            f64::from(self.width_px) / 2.0 + pixels_per_unit * x / (1.0 - z),
            f64::from(self.height_px) / 2.0 - pixels_per_unit * y / (1.0 - z),
        ])
    }

    pub(crate) fn unproject(&self, screen_px: [f64; 2]) -> Option<[f64; 3]> {
        let view = self.view_direction(screen_px)?;
        Some(rotate_back(&self.view_from_horizontal(), view))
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

fn eased(start_ns: u64, now_ns: u64, length_s: f64) -> f64 {
    smooth(now_ns.saturating_sub(start_ns) as f64 / 1e9 / length_s)
}

pub(crate) fn smooth(share: f64) -> f64 {
    let share = share.clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

pub(crate) fn view_from_horizontal(
    azimuth_rad: f64,
    altitude_rad: f64,
    roll_rad: f64,
) -> [[f64; 3]; 3] {
    let (sin_az, cos_az) = azimuth_rad.sin_cos();
    let (sin_alt, cos_alt) = altitude_rad.sin_cos();
    let (sin_roll, cos_roll) = roll_rad.sin_cos();
    let right = [-sin_az, -cos_az, 0.0];
    let up = [-sin_alt * cos_az, sin_alt * sin_az, cos_alt];
    [
        [0, 1, 2].map(|axis| cos_roll * right[axis] + sin_roll * up[axis]),
        [0, 1, 2].map(|axis| cos_roll * up[axis] - sin_roll * right[axis]),
        [-cos_alt * cos_az, cos_alt * sin_az, -sin_alt],
    ]
}

fn shortest_turn_rad(turn_rad: f64) -> f64 {
    (turn_rad + PI).rem_euclid(TAU) - PI
}

pub(crate) fn angles_from_view(view: &[[f64; 3]; 3]) -> [f64; 3] {
    let [right, up, back] = view;
    let level = back[0].hypot(back[1]);
    let altitude_rad = (-back[2]).atan2(level);
    if level < 1e-9 {
        [(-right[0]).atan2(-right[1]), altitude_rad, 0.0]
    } else {
        [back[1].atan2(-back[0]), altitude_rad, right[2].atan2(up[2])]
    }
}

pub(crate) fn rotate_back(matrix: &[[f64; 3]; 3], vector: [f64; 3]) -> [f64; 3] {
    let [x, y, z] = matrix;
    [0, 1, 2].map(|axis| x[axis] * vector[0] + y[axis] * vector[1] + z[axis] * vector[2])
}

pub(crate) fn azimuth_rad(horizontal: [f64; 3]) -> f64 {
    (-horizontal[1]).atan2(horizontal[0])
}
