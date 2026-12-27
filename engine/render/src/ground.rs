use std::ops::Range;

use crate::{Camera, create_pipeline};

const MARGIN_PX: f64 = 2.0;
const SHADER_ERROR: f64 = 2e-6;
const FLAT: f64 = 1e-9;

pub(crate) struct Horizon {
    pub(crate) sky_rows: Range<u32>,
    pub(crate) ground_rows: Range<u32>,
}

impl Horizon {
    pub(crate) fn new(camera: &Camera, ground_level: f32, [width_px, height_px]: [u32; 2]) -> Self {
        if ground_level <= -1.0 {
            return Self {
                sky_rows: 0..height_px,
                ground_rows: 0..0,
            };
        }
        let [right, up, back] = camera.zenith_view.map(f64::from);
        let level = f64::from(ground_level);
        let short_px = f64::from(width_px.min(height_px));
        let units_per_px = 2.0 * (f64::from(camera.fov_rad) / 4.0).tan() / short_px;
        let half_width = f64::from(width_px) / 2.0 * units_per_px;
        let half_height = f64::from(height_px) / 2.0 * units_per_px;
        let from_level = match back - level {
            flat if flat.abs() < FLAT => FLAT,
            steep => steep,
        };
        let [x, y] = [-right / from_level, -up / from_level];
        let radius_squared = x * x + y * y + (back + level) / from_level;
        let reach = radius_squared.max(0.0).sqrt();
        let inside = [y - reach, y + reach];
        let whole = (radius_squared - (x.abs() + half_width).powi(2)).sqrt();
        let outside = [
            if y - whole <= -half_height {
                y + whole
            } else {
                -half_height
            },
            if y + whole >= half_height {
                y - whole
            } else {
                half_height
            },
        ];
        let margin_px = MARGIN_PX + SHADER_ERROR / units_per_px;
        let rows = |[bottom, top]: [f64; 2]| {
            let first = (half_height - top) / units_per_px - margin_px;
            let end = (half_height - bottom) / units_per_px + margin_px;
            row(first.floor(), height_px)..row(end.ceil(), height_px)
        };
        let [ground, sky] = if from_level > 0.0 {
            [inside, outside]
        } else {
            [outside, inside]
        };
        Self {
            sky_rows: rows(sky),
            ground_rows: rows(ground),
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the cast saturates, and the row is clamped to the screen"
)]
pub(crate) fn row(px: f64, height_px: u32) -> u32 {
    (px as u32).min(height_px)
}

pub(crate) struct GroundPipeline {
    pipeline: wgpu::RenderPipeline,
}

impl GroundPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        view_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let pipeline = create_pipeline(
            device,
            "ground",
            &[Some(view_layout)],
            concat!(include_str!("view.wgsl"), include_str!("ground.wgsl")),
            &[],
            wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            },
        );
        Self { pipeline }
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, view: &wgpu::BindGroup) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, view, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera(altitude_deg: f32, roll_deg: f32, fov_deg: f32) -> Camera {
        let (sin, cos) = altitude_deg.to_radians().sin_cos();
        let (roll_sin, roll_cos) = roll_deg.to_radians().sin_cos();
        Camera {
            view_from_icrs: [[0.0; 3]; 3],
            fov_rad: fov_deg.to_radians(),
            zenith_view: [cos * roll_sin, cos * roll_cos, -sin],
        }
    }

    fn is_ground(camera: &Camera, level: f32, size_px: [u32; 2], x_px: u32, y_px: u32) -> bool {
        let [width, height] = size_px.map(f64::from);
        let unit = 2.0 * (f64::from(camera.fov_rad) / 4.0).tan() / width.min(height);
        let x = (f64::from(x_px) + 0.5 - width / 2.0) * unit;
        let y = (height / 2.0 - f64::from(y_px) - 0.5) * unit;
        let square = x * x + y * y;
        let [right, up, back] = camera.zenith_view.map(f64::from);
        (2.0 * (x * right + y * up) + (square - 1.0) * back) / (square + 1.0) < f64::from(level)
    }

    #[test]
    fn every_pixel_is_in_the_rows_of_its_side() {
        let mut rows_saved = 0;
        for size_px in [[27, 60], [60, 27], [40, 40]] {
            for altitude_deg in [
                -90.0, -50.0, -10.0, -1e-7, 0.0, 1e-12, 0.5, 20.0, 45.0, 89.0, 90.0,
            ] {
                for roll_deg in [0.0, 3.0, 45.0, 90.0, 180.0, 250.0] {
                    for fov_deg in [0.02, 5.0, 60.0, 90.0, 180.0] {
                        for level in [0.0, -0.3, -0.999, -1.0] {
                            let camera = camera(altitude_deg, roll_deg, fov_deg);
                            let horizon = Horizon::new(&camera, level, size_px);
                            for y_px in 0..size_px[1] {
                                for x_px in 0..size_px[0] {
                                    let rows = if is_ground(&camera, level, size_px, x_px, y_px) {
                                        &horizon.ground_rows
                                    } else {
                                        &horizon.sky_rows
                                    };
                                    assert!(
                                        rows.contains(&y_px),
                                        "altitude {altitude_deg} roll {roll_deg} fov {fov_deg} \
                                         level {level}: {x_px} {y_px}"
                                    );
                                }
                            }
                            rows_saved += 2 * size_px[1] as usize
                                - horizon.sky_rows.len()
                                - horizon.ground_rows.len();
                        }
                    }
                }
            }
        }
        assert!(rows_saved > 0);
    }

    #[test]
    fn a_level_view_splits_the_rows_at_the_horizon() {
        let horizon = Horizon::new(&camera(0.0, 0.0, 90.0), 0.0, [1080, 2400]);
        assert_eq!(horizon.sky_rows, 0..1203);
        assert_eq!(horizon.ground_rows, 1197..2400);
    }

    #[test]
    fn a_view_away_from_the_ground_needs_no_ground_rows() {
        let horizon = Horizon::new(&camera(60.0, 0.0, 20.0), 0.0, [1080, 1080]);
        assert_eq!(horizon.sky_rows, 0..1080);
        assert!(horizon.ground_rows.is_empty());
        let horizon = Horizon::new(&camera(-60.0, 0.0, 20.0), 0.0, [1080, 1080]);
        assert!(horizon.sky_rows.is_empty());
        assert_eq!(horizon.ground_rows, 0..1080);
    }
}
