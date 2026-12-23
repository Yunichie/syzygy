use std::f64::consts::{FRAC_PI_2, PI, TAU};

use astro::{multiply, rotate};

use crate::to_f32;

const MIN_FOV_RAD: f64 = PI / 180.0;
const MAX_FOV_RAD: f64 = PI;
pub(crate) const GLIDE_DECAY_S: f64 = 0.35;
pub(crate) const GLIDE_STOP_DP_PER_S: f64 = 20.0;
const TURN_S: f64 = 0.8;

#[derive(Clone, Copy, Debug)]
enum Motion {
    Still,
    Drag {
        anchor: [f64; 3],
        finger_px: [f64; 2],
    },
    Glide {
        velocity_px_per_s: [f64; 2],
        last_ns: Option<u64>,
    },
    Turn {
        start_ns: Option<u64>,
        eased: f64,
        animated: bool,
    },
}

#[derive(Debug)]
pub(crate) struct Camera {
    pub width_px: u32,
    pub height_px: u32,
    pub pixels_per_dp: f64,
    pub azimuth_rad: f64,
    pub altitude_rad: f64,
    pub fov_rad: f64,
    motion: Motion,
}

impl Camera {
    pub(crate) fn new(width_px: u32, height_px: u32, pixels_per_dp: f64) -> Self {
        Self {
            width_px,
            height_px,
            pixels_per_dp,
            azimuth_rad: PI,
            altitude_rad: PI / 6.0,
            fov_rad: FRAC_PI_2,
            motion: Motion::Still,
        }
    }

    pub(crate) fn drag_start(&mut self, finger_px: [f64; 2]) {
        if let Some(anchor) = self.unproject(finger_px) {
            self.motion = Motion::Drag { anchor, finger_px };
        }
    }

    pub(crate) fn drag_to(&mut self, finger_px: [f64; 2]) -> bool {
        let Motion::Drag { anchor, .. } = self.motion else {
            return false;
        };
        self.motion = Motion::Drag { anchor, finger_px };
        self.solve(anchor, finger_px)
    }

    pub(crate) fn drag_end(&mut self, velocity_px_per_s: [f64; 2]) {
        if let Motion::Drag { .. } = self.motion {
            self.motion = if velocity_px_per_s[0].hypot(velocity_px_per_s[1]) > 0.0 {
                Motion::Glide {
                    velocity_px_per_s,
                    last_ns: None,
                }
            } else {
                Motion::Still
            };
        }
    }

    pub(crate) fn zoom(&mut self, scale: f64) -> bool {
        if self.pixels_per_unit().is_none() {
            return false;
        }
        self.fov_rad = (self.fov_rad / scale).clamp(MIN_FOV_RAD, MAX_FOV_RAD);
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
            velocity_px_per_s: [mut velocity_x, mut velocity_y],
            last_ns,
        } = self.motion
        else {
            return false;
        };
        if let Some(last_ns) = last_ns {
            let dt_s = now_ns.saturating_sub(last_ns) as f64 / 1e9;
            let decay = (-dt_s / GLIDE_DECAY_S).exp();
            let travel_s = GLIDE_DECAY_S * (1.0 - decay);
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
            velocity_x *= decay;
            velocity_y *= decay;
        }
        self.motion = if velocity_x.hypot(velocity_y) >= GLIDE_STOP_DP_PER_S * self.pixels_per_dp {
            Motion::Glide {
                velocity_px_per_s: [velocity_x, velocity_y],
                last_ns: Some(now_ns),
            }
        } else {
            Motion::Still
        };
        true
    }

    pub(crate) fn start_turn(&mut self, animated: bool) {
        self.motion = Motion::Turn {
            start_ns: None,
            eased: 0.0,
            animated,
        };
    }

    pub(crate) fn is_turning(&self) -> bool {
        matches!(self.motion, Motion::Turn { .. })
    }

    pub(crate) fn step_turn(&mut self, now_ns: u64, target_rad: Option<[f64; 2]>) {
        let Motion::Turn {
            start_ns,
            eased: eased_before,
            animated,
        } = self.motion
        else {
            return;
        };
        let Some([azimuth_rad, altitude_rad]) = target_rad else {
            self.motion = Motion::Still;
            return;
        };
        let start_ns = start_ns.unwrap_or(now_ns);
        let s = (now_ns.saturating_sub(start_ns) as f64 / 1e9 / TURN_S).min(1.0);
        let eased = s * s * (3.0 - 2.0 * s);
        if eased >= 1.0 || !animated {
            self.azimuth_rad = azimuth_rad;
            self.altitude_rad = altitude_rad;
            self.motion = Motion::Still;
            return;
        }
        let share = (eased - eased_before) / (1.0 - eased_before);
        let sweep_rad = (azimuth_rad - self.azimuth_rad + PI).rem_euclid(TAU) - PI;
        self.azimuth_rad = (self.azimuth_rad + share * sweep_rad).rem_euclid(TAU);
        self.altitude_rad += share * (altitude_rad - self.altitude_rad);
        self.motion = Motion::Turn {
            start_ns: Some(start_ns),
            eased,
            animated,
        };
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
        let horizontal = rotate_back(&view_from_horizontal(0.0, self.altitude_rad), view);
        self.azimuth_rad = (azimuth_rad(anchor) - azimuth_rad(horizontal)).rem_euclid(TAU);
        true
    }

    pub(crate) fn to_render(&self, horizontal_from_icrs: [[f64; 3]; 3]) -> render::Camera {
        let view_from_horizontal = view_from_horizontal(self.azimuth_rad, self.altitude_rad);
        render::Camera {
            view_from_icrs: multiply(view_from_horizontal, horizontal_from_icrs)
                .map(|row| row.map(to_f32)),
            fov_rad: to_f32(self.fov_rad),
            zenith_view: view_from_horizontal.map(|row| to_f32(row[2])),
        }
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
        let shorter_px = self.width_px.min(self.height_px);
        (shorter_px > 0).then(|| f64::from(shorter_px) / 2.0 / (self.fov_rad / 4.0).tan())
    }

    pub(crate) fn project(&self, horizontal: [f64; 3]) -> Option<[f64; 2]> {
        let pixels_per_unit = self.pixels_per_unit()?;
        let [x, y, z] = rotate(
            view_from_horizontal(self.azimuth_rad, self.altitude_rad),
            horizontal,
        );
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
        Some(rotate_back(
            &view_from_horizontal(self.azimuth_rad, self.altitude_rad),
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

pub(crate) fn view_from_horizontal(azimuth_rad: f64, altitude_rad: f64) -> [[f64; 3]; 3] {
    let (sin_az, cos_az) = azimuth_rad.sin_cos();
    let (sin_alt, cos_alt) = altitude_rad.sin_cos();
    [
        [-sin_az, -cos_az, 0.0],
        [-sin_alt * cos_az, sin_alt * sin_az, cos_alt],
        [-cos_alt * cos_az, cos_alt * sin_az, -sin_alt],
    ]
}

pub(crate) fn rotate_back(matrix: &[[f64; 3]; 3], vector: [f64; 3]) -> [f64; 3] {
    let [x, y, z] = matrix;
    [0, 1, 2].map(|axis| x[axis] * vector[0] + y[axis] * vector[1] + z[axis] * vector[2])
}

pub(crate) fn azimuth_rad(horizontal: [f64; 3]) -> f64 {
    (-horizontal[1]).atan2(horizontal[0])
}
