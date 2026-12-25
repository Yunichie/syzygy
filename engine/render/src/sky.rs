use crate::create_pipeline;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkySun {
    pub direction_view: [f32; 3],
    pub low: f32,
}

const LUMINANCE: [f64; 3] = [0.2126, 0.7152, 0.0722];
const WARM: [f64; 3] = [1.912, 0.803, 0.268];

pub fn sky_at(base_linear: [f64; 3], low: f64, sin_altitude: f64, cos_to_sun: f64) -> [f64; 3] {
    let grey: f64 = (0..3).map(|axis| LUMINANCE[axis] * base_linear[axis]).sum();
    let horizon = (-5.0 * sin_altitude.max(0.0)).exp();
    let to_sun_rad = cos_to_sun.clamp(-1.0, 1.0).acos();
    let brightness = 0.65 + 0.45 * horizon + (-3.0 * to_sun_rad).exp();
    let white = (0.45 * horizon + 0.7 * (-5.0 * to_sun_rad).exp()).min(0.85);
    let warm = low * horizon * (-1.5 * to_sun_rad).exp();
    [0, 1, 2].map(|axis| {
        let pale = base_linear[axis] + (grey - base_linear[axis]) * white;
        ((pale + (grey * WARM[axis] - pale) * warm) * brightness).min(1.0)
    })
}

pub(crate) struct SkyPipeline {
    pipeline: wgpu::RenderPipeline,
}

impl SkyPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        view_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let pipeline = create_pipeline(
            device,
            "sky",
            &[Some(view_layout)],
            concat!(include_str!("view.wgsl"), include_str!("sky.wgsl")),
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

    const BASE: [f64; 3] = [0.16, 0.32, 0.75];

    fn towards_the_sun(sun_deg: f64, altitude_deg: f64) -> [f64; 3] {
        let low = (1.0 - sun_deg.abs() / 10.0).max(0.0);
        let to_sun_rad = (sun_deg - altitude_deg).to_radians();
        sky_at(BASE, low, altitude_deg.to_radians().sin(), to_sun_rad.cos())
    }

    #[test]
    fn the_sky_is_brightest_at_the_sun() {
        let green = |altitude_deg| towards_the_sun(30.0, altitude_deg)[1];
        for altitude_deg in [0.0, 15.0, 27.0, 33.0, 45.0, 90.0] {
            assert!(green(altitude_deg) < green(30.0), "{altitude_deg}");
        }
        assert!(green(30.0) > 1.4 * green(90.0));
    }

    #[test]
    fn the_horizon_is_paler_than_the_zenith() {
        let blueness = |sin_altitude: f64| {
            let [red, _, blue] = sky_at(BASE, 0.0, sin_altitude, 0.0);
            blue / red
        };
        assert!(blueness(0.0) < 0.7 * blueness(1.0));
    }

    #[test]
    fn the_glow_is_warm_only_when_the_sun_is_low() {
        let [red, _, blue] = towards_the_sun(0.0, 0.0);
        assert!(red > blue, "{red} {blue}");
        let [red, _, blue] = towards_the_sun(30.0, 0.0);
        assert!(red < blue, "{red} {blue}");
    }

    #[test]
    fn a_dark_sky_has_no_glow() {
        assert_eq!(sky_at([0.0; 3], 1.0, 0.0, 1.0), [0.0; 3]);
    }
}
