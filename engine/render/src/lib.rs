mod ground;
mod points;
mod view;

use ground::GroundPipeline;
use points::PointsPipeline;
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use view::ViewUniforms;

pub const MAX_BODIES: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Auto,
    Vulkan,
    Gles,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuInfo {
    pub backend: Backend,
    pub adapter_name: String,
    pub driver: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub world_to_view: [[f32; 3]; 3],
    pub fov_rad: f32,
    pub zenith_view: [f32; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawList {
    pub camera: Camera,
    pub bodies: Vec<PointInstance>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointInstance {
    pub direction: [f32; 3],
    pub size_dp: f32,
    pub color_linear: [f32; 3],
}

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("invalid argument: {reason}")]
    InvalidArgument { reason: String },
    #[error("no compatible GPU for {backend:?}")]
    NoGpu { backend: Backend },
    #[error("graphics setup failed: {reason}")]
    Setup { reason: String },
}

pub struct SurfaceRenderer {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    configured: bool,
    pixels_per_dp: f32,
    view: ViewUniforms,
    points: PointsPipeline,
    ground: GroundPipeline,
    gpu: Gpu,
}

impl SurfaceRenderer {
    /// # Safety
    ///
    /// `window` and `display` must be valid handles, and the window must stay alive until the
    /// returned renderer is dropped. wgpu keeps the raw handles without owning the window.
    pub unsafe fn new(
        window: RawWindowHandle,
        display: RawDisplayHandle,
        width_px: u32,
        height_px: u32,
        pixels_per_dp: f32,
        backend: Backend,
        points: &[PointInstance],
    ) -> Result<Self, RenderError> {
        check_pixels_per_dp(pixels_per_dp)?;
        let make_surface = |instance: &wgpu::Instance| {
            let target = wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(display),
                raw_window_handle: window,
            };
            // SAFETY: the caller of `new` guarantees both handles are valid and the window
            // outlives the renderer, which owns the surface.
            unsafe { instance.create_surface_unsafe(target) }
                .map(Some)
                .map_err(|error| RenderError::Setup {
                    reason: error.to_string(),
                })
        };
        let (gpu, surface) = open_gpu(backend, &make_surface)?;
        let surface = surface.ok_or_else(|| RenderError::Setup {
            reason: "no surface was created".to_owned(),
        })?;
        let capabilities = surface.get_capabilities(&gpu.adapter);
        let format = capabilities
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::is_srgb)
            .or(capabilities.formats.first().copied())
            .ok_or_else(|| RenderError::Setup {
                reason: "the surface offers no texture formats".to_owned(),
            })?;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: width_px,
            height: height_px,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: capabilities
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: Vec::new(),
        };
        let view = ViewUniforms::new(&gpu.device, format);
        let points = PointsPipeline::new(&gpu.device, format, view.layout(), points)?;
        let ground = GroundPipeline::new(&gpu.device, format, view.layout());
        let mut renderer = Self {
            surface,
            config,
            configured: false,
            pixels_per_dp,
            view,
            points,
            ground,
            gpu,
        };
        renderer.resize(width_px, height_px);
        Ok(renderer)
    }

    pub fn resize(&mut self, width_px: u32, height_px: u32) {
        let max_px = self.gpu.device.limits().max_texture_dimension_2d;
        self.config.width = width_px;
        self.config.height = height_px;
        self.configured = (1..=max_px).contains(&width_px) && (1..=max_px).contains(&height_px);
        if self.configured {
            self.surface.configure(&self.gpu.device, &self.config);
        }
    }

    pub fn render(&mut self, draw: &DrawList) -> Result<(), RenderError> {
        if !self.configured {
            return Ok(());
        }
        self.points.write_bodies(&self.gpu.queue, &draw.bodies)?;
        for _ in 0..2 {
            let frame = match self.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(frame) => frame,
                wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                    self.present(frame, draw);
                    self.surface.configure(&self.gpu.device, &self.config);
                    return Ok(());
                }
                wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                    return Ok(());
                }
                wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                    self.surface.configure(&self.gpu.device, &self.config);
                    continue;
                }
                wgpu::CurrentSurfaceTexture::Validation => {
                    return Err(RenderError::Setup {
                        reason: "the surface rejected the frame request".to_owned(),
                    });
                }
            };
            self.present(frame, draw);
            return Ok(());
        }
        Err(RenderError::Setup {
            reason: "the surface stayed unusable after reconfiguring".to_owned(),
        })
    }

    pub fn gpu_info(&self) -> GpuInfo {
        let info = self.gpu.adapter.get_info();
        GpuInfo {
            backend: match info.backend {
                wgpu::Backend::Vulkan => Backend::Vulkan,
                _ => Backend::Gles,
            },
            adapter_name: info.name,
            driver: format!("{} {}", info.driver, info.driver_info)
                .trim()
                .to_owned(),
        }
    }

    fn present(&self, frame: wgpu::SurfaceTexture, draw: &DrawList) {
        let target = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        draw_frame(
            &self.gpu,
            &self.view,
            &self.points,
            &self.ground,
            &target,
            self.pixels_per_dp,
            draw,
        );
        self.gpu.queue.present(frame);
    }
}

struct Gpu {
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
}

type MakeSurface<'a> =
    dyn Fn(&wgpu::Instance) -> Result<Option<wgpu::Surface<'static>>, RenderError> + 'a;

fn backends_to_try(backend: Backend) -> &'static [wgpu::Backends] {
    match backend {
        Backend::Auto => &[wgpu::Backends::VULKAN, wgpu::Backends::GL],
        Backend::Vulkan => &[wgpu::Backends::VULKAN],
        Backend::Gles => &[wgpu::Backends::GL],
    }
}

pub fn check_pixels_per_dp(pixels_per_dp: f32) -> Result<(), RenderError> {
    if pixels_per_dp.is_finite() && pixels_per_dp > 0.0 {
        Ok(())
    } else {
        Err(RenderError::InvalidArgument {
            reason: format!("pixels_per_dp must be finite and greater than 0, got {pixels_per_dp}"),
        })
    }
}

fn open_gpu(
    backend: Backend,
    make_surface: &MakeSurface,
) -> Result<(Gpu, Option<wgpu::Surface<'static>>), RenderError> {
    for &backends in backends_to_try(backend) {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = backends;
        descriptor.flags.remove(wgpu::InstanceFlags::DEBUG);
        descriptor.flags |= wgpu::InstanceFlags::DISCARD_HAL_LABELS;
        let instance = wgpu::Instance::new(descriptor);
        let Ok(surface) = make_surface(&instance) else {
            continue;
        };
        let Ok(adapter) =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: surface.as_ref(),
                ..wgpu::RequestAdapterOptions::default()
            }))
        else {
            continue;
        };
        let Ok((device, queue)) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                required_limits:
                    wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
                ..wgpu::DeviceDescriptor::default()
            }))
        else {
            continue;
        };
        return Ok((
            Gpu {
                adapter,
                device,
                queue,
            },
            surface,
        ));
    }
    Err(RenderError::NoGpu { backend })
}

fn draw_frame(
    gpu: &Gpu,
    view: &ViewUniforms,
    points: &PointsPipeline,
    ground: &GroundPipeline,
    target: &wgpu::TextureView,
    pixels_per_dp: f32,
    draw: &DrawList,
) {
    let size = target.texture().size();
    view.write(
        &gpu.queue,
        size.width,
        size.height,
        pixels_per_dp,
        &draw.camera,
    );
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..wgpu::RenderPassDescriptor::default()
        });
        points.draw(&mut pass, view.bind_group());
        ground.draw(&mut pass, view.bind_group());
    }
    gpu.queue.submit([encoder.finish()]);
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: [f32; 3] = [1.0, 1.0, 1.0];
    const BOTH_BACKENDS: [Backend; 2] = [Backend::Vulkan, Backend::Gles];

    const IDENTITY: Camera = Camera {
        world_to_view: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        fov_rad: std::f32::consts::PI,
        zenith_view: [0.0, 0.0, 0.0],
    };

    fn point(direction: [f32; 3], size_dp: f32) -> PointInstance {
        PointInstance {
            direction,
            size_dp,
            color_linear: WHITE,
        }
    }

    fn list(camera: Camera, bodies: &[PointInstance]) -> DrawList {
        DrawList {
            camera,
            bodies: bodies.to_vec(),
        }
    }

    fn render_offscreen(
        backend: Backend,
        width_px: u32,
        height_px: u32,
        pixels_per_dp: f32,
        points: &[PointInstance],
        draw: &DrawList,
    ) -> Result<Vec<u8>, RenderError> {
        render_offscreen_as(
            backend,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            [width_px, height_px],
            pixels_per_dp,
            points,
            draw,
        )
    }

    fn render_offscreen_as(
        backend: Backend,
        format: wgpu::TextureFormat,
        [width_px, height_px]: [u32; 2],
        pixels_per_dp: f32,
        points: &[PointInstance],
        draw: &DrawList,
    ) -> Result<Vec<u8>, RenderError> {
        check_pixels_per_dp(pixels_per_dp)?;
        let (gpu, _) = open_gpu(backend, &|_| Ok(None))?;
        let size = wgpu::Extent3d {
            width: width_px,
            height: height_px,
            depth_or_array_layers: 1,
        };
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = ViewUniforms::new(&gpu.device, format);
        let mut pipeline = PointsPipeline::new(&gpu.device, format, view.layout(), points)?;
        let ground = GroundPipeline::new(&gpu.device, format, view.layout());
        let target = texture.create_view(&wgpu::TextureViewDescriptor::default());
        pipeline.write_bodies(&gpu.queue, &draw.bodies)?;
        draw_frame(
            &gpu,
            &view,
            &pipeline,
            &ground,
            &target,
            pixels_per_dp,
            draw,
        );

        let bytes_per_row = width_px * 4;
        let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(bytes_per_row * height_px),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(height_px),
                },
            },
            size,
        );
        gpu.queue.submit([encoder.finish()]);
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, |result| result.unwrap());
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        let image = readback.slice(..).get_mapped_range().unwrap().to_vec();
        Ok(image)
    }

    fn pixel(image: &[u8], width_px: u32, x: u32, y: u32) -> [u8; 4] {
        let start = ((y * width_px + x) * 4) as usize;
        [
            image[start],
            image[start + 1],
            image[start + 2],
            image[start + 3],
        ]
    }

    #[test]
    fn non_srgb_target_still_shows_srgb_colours() {
        let grey = PointInstance {
            direction: [0.0, 0.0, -1.0],
            size_dp: 8.0,
            color_linear: [0.5, 0.5, 0.5],
        };
        for backend in BOTH_BACKENDS {
            for format in [
                wgpu::TextureFormat::Rgba8UnormSrgb,
                wgpu::TextureFormat::Rgba8Unorm,
            ] {
                let image = render_offscreen_as(
                    backend,
                    format,
                    [64, 64],
                    1.0,
                    &[grey],
                    &list(IDENTITY, &[]),
                )
                .unwrap();
                let red = pixel(&image, 64, 32, 32)[0];
                assert!((187..=189).contains(&red), "{backend:?} {format:?}: {red}");
            }
        }
    }

    #[test]
    fn auto_reaches_gles_when_vulkan_cannot_make_a_surface() {
        let calls = std::cell::Cell::new(0);
        let fail_first = |_: &wgpu::Instance| {
            calls.set(calls.get() + 1);
            if calls.get() == 1 {
                Err(RenderError::Setup {
                    reason: "no Vulkan surface".to_owned(),
                })
            } else {
                Ok(None)
            }
        };
        let (gpu, _) = open_gpu(Backend::Auto, &fail_first).unwrap();
        assert_eq!(gpu.adapter.get_info().backend, wgpu::Backend::Gl);
    }

    #[test]
    fn auto_tries_vulkan_then_gles() {
        assert_eq!(
            backends_to_try(Backend::Auto),
            [wgpu::Backends::VULKAN, wgpu::Backends::GL]
        );
        assert_eq!(backends_to_try(Backend::Vulkan), [wgpu::Backends::VULKAN]);
        assert_eq!(backends_to_try(Backend::Gles), [wgpu::Backends::GL]);
    }

    #[test]
    fn point_ahead_lights_centre_pixel_only() {
        for backend in BOTH_BACKENDS {
            let image = render_offscreen(
                backend,
                64,
                64,
                1.0,
                &[point([0.0, 0.0, -1.0], 8.0)],
                &list(IDENTITY, &[]),
            )
            .unwrap();
            assert!(pixel(&image, 64, 32, 32)[0] > 200, "{backend:?}");
            assert_eq!(pixel(&image, 64, 0, 0), [0, 0, 0, 255], "{backend:?}");
        }
    }

    #[test]
    fn no_points_draws_a_black_frame() {
        for backend in BOTH_BACKENDS {
            let image = render_offscreen(backend, 64, 64, 1.0, &[], &list(IDENTITY, &[])).unwrap();
            assert!(
                image
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|rgba| *rgba == [0, 0, 0, 255]),
                "{backend:?}"
            );
        }
    }

    #[test]
    fn point_behind_camera_is_not_drawn() {
        for backend in BOTH_BACKENDS {
            let image = render_offscreen(
                backend,
                64,
                64,
                1.0,
                &[point([0.0, 0.0, 1.0], 8.0)],
                &list(IDENTITY, &[]),
            )
            .unwrap();
            assert!(
                image
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|rgba| rgba[..3] == [0, 0, 0]),
                "{backend:?}"
            );
        }
    }

    #[test]
    fn point_beyond_ninety_degrees_is_drawn() {
        let camera = Camera {
            fov_rad: std::f32::consts::PI,
            ..IDENTITY
        };
        for backend in BOTH_BACKENDS {
            let image = render_offscreen(
                backend,
                64,
                192,
                1.0,
                &[point([0.0, 0.866_025_4, 0.5], 8.0)],
                &list(camera, &[]),
            )
            .unwrap();
            assert!(pixel(&image, 64, 32, 40)[0] > 200, "{backend:?}");
            assert!(pixel(&image, 64, 32, 96)[0] < 10, "{backend:?}");
        }
    }

    #[test]
    fn point_lands_at_stereographic_pixel_with_aspect_correction() {
        let direction = [0.447_214, 0.0, -0.894_427];
        for backend in BOTH_BACKENDS {
            let image = render_offscreen(
                backend,
                128,
                64,
                1.0,
                &[point(direction, 8.0)],
                &list(IDENTITY, &[]),
            )
            .unwrap();
            assert!(pixel(&image, 128, 71, 32)[0] > 200, "{backend:?}");
            assert!(pixel(&image, 128, 64, 32)[0] < 10, "{backend:?}");
        }
    }

    #[test]
    fn rejects_non_positive_pixels_per_dp() {
        for pixels_per_dp in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert!(matches!(
                render_offscreen(
                    Backend::Auto,
                    64,
                    64,
                    pixels_per_dp,
                    &[],
                    &list(IDENTITY, &[])
                ),
                Err(RenderError::InvalidArgument { .. })
            ));
        }
    }

    #[test]
    fn fov_scales_stereographic_projection() {
        let camera = Camera {
            fov_rad: std::f32::consts::FRAC_PI_2,
            ..IDENTITY
        };
        let angle = 20f32.to_radians();
        let direction = [angle.sin(), 0.0, -angle.cos()];
        for backend in BOTH_BACKENDS {
            let image = render_offscreen(
                backend,
                64,
                64,
                1.0,
                &[point(direction, 8.0)],
                &list(camera, &[]),
            )
            .unwrap();
            assert!(pixel(&image, 64, 45, 32)[0] > 200, "{backend:?}");
            assert!(pixel(&image, 64, 32, 32)[0] < 10, "{backend:?}");
        }
    }

    #[test]
    fn rotation_brings_world_point_to_centre() {
        let camera = Camera {
            world_to_view: [[0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [-1.0, 0.0, 0.0]],
            fov_rad: std::f32::consts::FRAC_PI_2,
            ..IDENTITY
        };
        for backend in BOTH_BACKENDS {
            let image = render_offscreen(
                backend,
                64,
                64,
                1.0,
                &[point([1.0, 0.0, 0.0], 8.0)],
                &list(camera, &[]),
            )
            .unwrap();
            assert!(pixel(&image, 64, 32, 32)[0] > 200, "{backend:?}");
            let image = render_offscreen(
                backend,
                64,
                64,
                1.0,
                &[point([-1.0, 0.0, 0.0], 8.0)],
                &list(camera, &[]),
            )
            .unwrap();
            assert!(
                image
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|rgba| rgba[..3] == [0, 0, 0]),
                "{backend:?}"
            );
        }
    }

    #[test]
    fn body_ahead_lights_centre_pixel() {
        for backend in BOTH_BACKENDS {
            let image = render_offscreen(
                backend,
                64,
                64,
                1.0,
                &[],
                &list(IDENTITY, &[point([0.0, 0.0, -1.0], 8.0)]),
            )
            .unwrap();
            assert!(pixel(&image, 64, 32, 32)[0] > 200, "{backend:?}");
            assert_eq!(pixel(&image, 64, 0, 0), [0, 0, 0, 255], "{backend:?}");
        }
    }

    #[test]
    fn ground_fills_below_the_horizon() {
        let camera = Camera {
            zenith_view: [0.0, 1.0, 0.0],
            ..IDENTITY
        };
        for backend in BOTH_BACKENDS {
            let image = render_offscreen(backend, 64, 64, 1.0, &[], &list(camera, &[])).unwrap();
            let [red, green, ..] = pixel(&image, 64, 32, 60);
            assert!((27..=30).contains(&red), "{backend:?}: {red}");
            assert!((23..=27).contains(&green), "{backend:?}: {green}");
            assert_eq!(pixel(&image, 64, 32, 4), [0, 0, 0, 255], "{backend:?}");
        }
    }

    #[test]
    fn star_below_the_horizon_is_hidden() {
        let camera = Camera {
            zenith_view: [0.0, 1.0, 0.0],
            ..IDENTITY
        };
        for backend in BOTH_BACKENDS {
            let image = render_offscreen(
                backend,
                64,
                64,
                1.0,
                &[point([0.0, -0.5, -0.866], 8.0)],
                &list(camera, &[]),
            )
            .unwrap();
            let red = pixel(&image, 64, 32, 40)[0];
            assert!(red <= 30, "{backend:?}: {red}");
        }
    }

    #[test]
    fn too_many_bodies_are_rejected() {
        let draw = list(IDENTITY, &[point([0.0, 0.0, -1.0], 8.0); MAX_BODIES + 1]);
        assert!(matches!(
            points::body_bytes(&draw.bodies),
            Err(RenderError::InvalidArgument { .. })
        ));
    }
}
