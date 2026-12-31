#[macro_use]
mod shader;

mod arcs;
mod caps;
mod cover;
mod deep_sky;
mod discs;
mod frame;
mod glass;
mod ground;
mod labels;
mod lines;
mod milky_way;
mod points;
mod records;
mod sky;
mod view;

use std::cell::LazyCell;
use std::ops::Range;

use arcs::ArcsPipeline;
use caps::Window;
use cover::{Area, Cover};
use deep_sky::DeepSkyPipeline;
use discs::DiscsPipeline;
pub use discs::SmallerMaps;
use frame::FrameInstances;
use glass::{Band, GlassPipeline, sky_format};
use ground::{GroundPipeline, Horizon};
use labels::LabelsPipeline;
use lines::LinesPipeline;
use milky_way::MilkyWayPipeline;
use points::PointsPipeline;
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use shader::Shader;
use sky::SkyPipeline;
pub use sky::{SkySun, sky_at};
use view::VIEWS;

pub const MAX_BODIES: usize = 329;
pub const MAX_DISCS: usize = 9;
pub const MAX_MAPS: usize = 16;
pub const MILKY_WAY_MAP: usize = 10;
pub const ATLAS_SIZE_PX: u32 = 2048;
pub const MAX_LABELS: usize = 128;
pub const MAX_ARCS: usize = 256;
pub const MAX_LENSES: usize = 8;
const MEMORY_BLOCK_BYTES: std::ops::Range<u64> = 4 << 20..8 << 20;

const ADDED: wgpu::BlendState = {
    let component = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    };
    wgpu::BlendState {
        color: component,
        alpha: component,
    }
};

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
    pub view_from_icrs: [[f32; 3]; 3],
    pub fov_rad: f32,
    pub zenith_view: [f32; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawList {
    pub camera: Camera,
    pub star_motion: StarMotion,
    pub bodies: Vec<PointInstance>,
    pub faint_stars: Vec<PackedPoint>,
    pub faint_version: u32,
    pub galaxies: Vec<PackedObject>,
    pub galaxy_version: u32,
    pub discs: Vec<DiscInstance>,
    pub labels: Vec<LabelInstance>,
    pub sky_linear: [f32; 3],
    pub sun: Option<SkySun>,
    pub ground_linear: [f32; 3],
    pub limit_mag: f32,
    pub full_brightness_mag: f32,
    pub arcs: Vec<ArcInstance>,
    pub line_alpha: f32,
    pub figure: Option<u32>,
    pub milky_way_alpha: f32,
    pub deep_sky_count: u32,
    pub deep_sky_alpha: f32,
    pub deep_sky_limit_mag: f32,
    pub atmosphere: f32,
    pub ground_level: f32,
    pub line_reach: f32,
    pub grid: f32,
    pub night: f32,
    pub lenses: Vec<LensInstance>,
    pub glass_shade: f32,
    pub glass_solid: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArcInstance {
    pub centre: [f32; 3],
    pub cosine: [f32; 3],
    pub sine: [f32; 3],
    pub half_span_rad: f32,
    pub dashes_per_rad: f32,
    pub first_dash: f32,
    pub dash_share: f32,
    pub alpha: f32,
    pub half_width_dp: f32,
    pub refracted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LensKind {
    Bar,
    Panel,
    Ring,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LensInstance {
    pub rect_px: [f32; 4],
    pub radius_px: f32,
    pub edge_dp: f32,
    pub alpha: f32,
    pub kind: LensKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointInstance {
    pub direction: [f32; 3],
    pub color_linear: [f32; 3],
    pub motion_rad_per_year: [f32; 3],
    pub moves: bool,
    pub v_mag: f32,
}

pub type PackedPoint = [u8; records::RECORD_BYTES];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineInstance {
    pub from: [f32; 3],
    pub from_motion_rad_per_year: [f32; 3],
    pub to: [f32; 3],
    pub to_motion_rad_per_year: [f32; 3],
    pub constellation: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeepSkyShape {
    Glow,
    OpenCluster,
    GlobularCluster,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeepSkyInstance {
    pub direction: [f32; 3],
    pub major: [f32; 3],
    pub minor: [f32; 3],
    pub color_linear: [f32; 3],
    pub display_mag: f32,
    pub shape: DeepSkyShape,
}

pub type PackedObject = [u8; records::RECORD_BYTES];

#[derive(Clone, Copy, Debug, Default)]
pub struct Geometry<'a> {
    pub points: &'a [PointInstance],
    pub lines: &'a [LineInstance],
    pub deep_sky: &'a [DeepSkyInstance],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StarMotion {
    pub earth_beta: [f32; 3],
    pub years: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AtlasRect {
    pub x_px: u32,
    pub y_px: u32,
    pub width_px: u32,
    pub height_px: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LabelInstance {
    pub direction: [f32; 3],
    pub offset_px: [f32; 2],
    pub size_px: [f32; 2],
    pub atlas_px: [f32; 2],
    pub ink_linear: [f32; 3],
    pub alpha: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shading {
    Glowing,
    Airless,
    Cloudy,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DiscInstance {
    pub centre_px: [f32; 2],
    pub right_px: [f32; 2],
    pub up_px: [f32; 2],
    pub body_from_disc: [[f32; 3]; 3],
    pub axis_ratio: f32,
    pub sun_body: [f32; 3],
    pub lit_linear: [f32; 3],
    pub night_linear: [f32; 3],
    pub alpha: f32,
    pub shading: Shading,
    pub map: Option<usize>,
    pub ring: Option<RingInstance>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingInstance {
    pub map: usize,
    pub inner: f32,
    pub outer: f32,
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
    pipelines: Pipelines,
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
        [width_px, height_px]: [u32; 2],
        pixels_per_dp: f32,
        backend: Backend,
        early: Option<EarlyRenderer>,
        geometry: Geometry<'_>,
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
        let early = early.and_then(|EarlyRenderer { gpu, pipelines }| {
            let surface = make_surface(&gpu.instance).ok()??;
            gpu.adapter.is_surface_supported(&surface).then_some((
                gpu,
                Some(surface),
                Some(pipelines),
            ))
        });
        let (gpu, surface, early_pipelines) = match early {
            Some(opened) => opened,
            None => {
                let (gpu, surface) = open_gpu(backend, &make_surface)?;
                (gpu, surface, None)
            }
        };
        let surface = surface.ok_or_else(|| RenderError::Setup {
            reason: "no surface was created".to_owned(),
        })?;
        let capabilities = surface.get_capabilities(&gpu.adapter);
        let format = capabilities
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::has_srgb_suffix)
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
        let mut pipelines = Pipelines::fitted(early_pipelines, &gpu, format, geometry)?;
        pipelines.quick_frames = QUICK_FRAMES;
        let mut renderer = Self {
            surface,
            config,
            configured: false,
            pixels_per_dp,
            pipelines,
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
            self.pipelines
                .glass
                .resize(&self.gpu.device, [width_px, height_px]);
        }
    }

    pub fn finish_last_frame(&self) -> Result<(), RenderError> {
        self.gpu
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .map(|_| ())
            .map_err(|error| RenderError::Setup {
                reason: error.to_string(),
            })
    }

    pub fn draw_everything(&mut self) {
        self.pipelines.quick_frames = 0;
    }

    pub fn render(&mut self, draw: &DrawList) -> Result<bool, RenderError> {
        if !self.configured {
            return Ok(false);
        }
        self.pipelines
            .write(&self.gpu.device, &self.gpu.queue, self.pixels_per_dp, draw)?;
        for _ in 0..2 {
            let frame = match self.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(frame) => frame,
                wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                    self.present(frame, draw);
                    self.surface.configure(&self.gpu.device, &self.config);
                    return Ok(true);
                }
                wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                    return Ok(false);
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
            return Ok(true);
        }
        Err(RenderError::Setup {
            reason: "the surface stayed unusable after reconfiguring".to_owned(),
        })
    }

    pub fn upload_label(
        &mut self,
        rect: AtlasRect,
        ink_and_halo: &[u8],
    ) -> Result<(), RenderError> {
        self.pipelines
            .labels
            .upload(&self.gpu.device, &self.gpu.queue, rect, ink_and_halo)
    }

    pub fn upload_map(
        &mut self,
        slot: usize,
        rgba: &[u8],
        smaller: &SmallerMaps,
    ) -> Result<(), RenderError> {
        self.pipelines
            .discs
            .upload(&self.gpu.device, &self.gpu.queue, slot, rgba, smaller)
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
            &self.pipelines,
            &target,
            self.pixels_per_dp,
            draw,
        );
        self.gpu.queue.present(frame);
    }
}

const QUICK_FRAMES: u8 = 3;

struct Pipelines {
    views: [wgpu::BindGroup; VIEWS],
    sky: SkyPipeline,
    milky_way: MilkyWayPipeline,
    deep_sky: DeepSkyPipeline,
    arcs: ArcsPipeline,
    lines: LinesPipeline,
    points: PointsPipeline,
    discs: DiscsPipeline,
    ground: GroundPipeline,
    labels: LabelsPipeline,
    glass: GlassPipeline,
    frame: FrameInstances,
    quick_frames: u8,
}

impl Pipelines {
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        size_px: [u32; 2],
        geometry: Geometry<'_>,
    ) -> Result<Self, RenderError> {
        let sky_format = sky_format(format);
        let frame = FrameInstances::new(device);
        let [first, second, third] = [0, 1, 2].map(|slot| frame.uniforms(device, "view", slot));
        let (layout, view) = first;
        let views = [view, second.1, third.1];
        let layout = &layout;
        let buffer = frame.buffer();
        let discs = DiscsPipeline::new(device, queue, sky_format, layout, buffer);
        Ok(Self {
            sky: SkyPipeline::new(device, sky_format, layout),
            milky_way: MilkyWayPipeline::new(device, sky_format, layout, discs.map_layout()),
            deep_sky: DeepSkyPipeline::new(device, sky_format, layout, geometry.deep_sky)?,
            arcs: ArcsPipeline::new(device, sky_format, layout, buffer),
            lines: LinesPipeline::new(device, sky_format, layout, geometry.lines)?,
            points: PointsPipeline::new(device, sky_format, layout, geometry.points, buffer)?,
            discs,
            ground: GroundPipeline::new(device, sky_format, layout),
            labels: LabelsPipeline::new(device, sky_format, layout, buffer),
            glass: GlassPipeline::new(device, format, size_px, &frame),
            views,
            frame,
            quick_frames: 0,
        })
    }

    fn fitted(
        early: Option<Self>,
        gpu: &Gpu,
        format: wgpu::TextureFormat,
        geometry: Geometry<'_>,
    ) -> Result<Self, RenderError> {
        let Some(mut pipelines) = early.filter(|_| sky_format(format) == sky_format(LIKELY_FORMAT))
        else {
            return Self::new(&gpu.device, &gpu.queue, format, [1, 1], geometry);
        };
        if format != LIKELY_FORMAT {
            pipelines.glass = GlassPipeline::new(&gpu.device, format, [1, 1], &pipelines.frame);
        }
        pipelines.set_geometry(&gpu.device, geometry)?;
        Ok(pipelines)
    }

    fn set_geometry(
        &mut self,
        device: &wgpu::Device,
        geometry: Geometry<'_>,
    ) -> Result<(), RenderError> {
        self.points.set_stars(device, geometry.points)?;
        self.lines.set_lines(device, geometry.lines)?;
        self.deep_sky.set_objects(device, geometry.deep_sky)
    }

    fn write(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pixels_per_dp: f32,
        draw: &DrawList,
    ) -> Result<(), RenderError> {
        self.deep_sky.check(draw.deep_sky_count)?;
        if self.quick_frames > 1 {
            self.quick_frames -= 1;
        }
        self.frame.clear();
        self.points
            .write_bodies(&mut self.frame, &draw.bodies, draw.limit_mag)?;
        self.points
            .write_faint(device, &draw.faint_stars, draw.faint_version)?;
        self.deep_sky
            .write_galaxies(device, &draw.galaxies, draw.galaxy_version)?;
        let screen_px = self.glass.screen_px();
        let horizon = Horizon::new(&draw.camera, draw.ground_level, screen_px);
        let sky_px = [screen_px[0], horizon.sky_rows.end].map(|side_px| side_px as f32);
        self.discs.write(&mut self.frame, &draw.discs, sky_px)?;
        self.glass
            .write(device, &mut self.frame, pixels_per_dp, draw)?;
        view::write(
            &mut self.frame,
            screen_px,
            pixels_per_dp,
            draw,
            self.glass.bands(),
        );
        let [whole, ..] = self.glass.bands();
        let screen = Window::new(screen_px, &whole.rows, pixels_per_dp, draw);
        self.points.look(&screen, draw.limit_mag);
        self.lines.look(&screen);
        self.arcs.write(&mut self.frame, &draw.arcs)?;
        self.labels.write_labels(&mut self.frame, &draw.labels)?;
        self.frame.write(queue);
        Ok(())
    }

    fn draw_sky(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        view: &wgpu::BindGroup,
        band: &Band,
        window: &Window,
        cover: &Cover,
        draw: &DrawList,
    ) {
        let Self {
            sky,
            milky_way,
            deep_sky,
            arcs,
            lines,
            points,
            discs,
            ground,
            labels,
            ..
        } = self;
        let [width_px, height_px] = cover.screen_px;
        let lift_px = band.lift_px as f32;
        pass.set_bind_group(0, view, &[]);
        pass.set_viewport(0.0, -lift_px, width_px as f32, height_px as f32, 0.0, 1.0);
        let keep_area = |pass: &mut wgpu::RenderPass<'_>, Area { columns, rows }: Area| {
            let [start, end] = [rows.start, rows.end]
                .map(|row| row.clamp(band.rows.start, band.rows.end) - band.lift_px);
            let rows = start..end.max(start);
            Area { columns, rows }.keep(pass);
        };
        let keep = |pass: &mut wgpu::RenderPass<'_>, rows: &Range<u32>| {
            let columns = 0..width_px;
            let rows = rows.clone();
            keep_area(pass, Area { columns, rows });
        };
        let Horizon {
            sky_rows,
            ground_rows,
        } = Horizon::new(&draw.camera, draw.ground_level, cover.screen_px);
        let [sky_rows, ground_rows] = [sky_rows, ground_rows]
            .map(|rows| rows.start.max(band.rows.start)..rows.end.min(band.rows.end));
        if !sky_rows.is_empty() {
            cover.beside(&sky_rows, |area| {
                keep_area(pass, area);
                if draw.sun.is_some() {
                    sky.draw(pass);
                }
                if draw.milky_way_alpha > 0.0
                    && let Some(map) = discs.map(MILKY_WAY_MAP)
                {
                    milky_way.draw(pass, map);
                }
            });
            keep(pass, &sky_rows);
            let is_first_frame = self.quick_frames + 1 == QUICK_FRAMES;
            if !is_first_frame {
                deep_sky.draw(pass, draw.deep_sky_count);
            }
            if draw.deep_sky_alpha > 0.0 {
                deep_sky.draw_galaxies(pass);
            }
            arcs.draw(pass);
            if draw.line_alpha > 0.0 {
                lines.draw(pass, window);
            }
            points.draw_stars(pass, window, draw.limit_mag);
            points.draw_faint(pass, window, draw.limit_mag);
            discs.draw(pass);
            points.draw_bodies(pass);
        }
        cover.beside(&ground_rows, |area| {
            keep_area(pass, area);
            ground.draw(pass);
        });
        keep(pass, &band.rows);
        labels.draw(pass);
    }
}

struct Gpu {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
}

const LIKELY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

pub struct EarlyRenderer {
    gpu: Gpu,
    pipelines: Pipelines,
}

impl EarlyRenderer {
    pub fn open(backend: Backend) -> Result<Self, RenderError> {
        if backend == Backend::Gles {
            return Err(RenderError::NoGpu { backend });
        }
        let (gpu, _) = open_gpu(Backend::Vulkan, &|_| Ok(None))?;
        let pipelines = Pipelines::new(
            &gpu.device,
            &gpu.queue,
            LIKELY_FORMAT,
            [1, 1],
            Geometry::default(),
        )?;
        Ok(Self { gpu, pipelines })
    }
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
        descriptor
            .flags
            .remove(wgpu::InstanceFlags::DEBUG | wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL);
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
                required_features: shader::ready_made(&adapter),
                required_limits:
                    wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::Manual {
                    suballocated_device_memory_block_size: MEMORY_BLOCK_BYTES,
                },
                ..wgpu::DeviceDescriptor::default()
            }))
        else {
            continue;
        };
        return Ok((
            Gpu {
                instance,
                adapter,
                device,
                queue,
            },
            surface,
        ));
    }
    Err(RenderError::NoGpu { backend })
}

fn write_f32s(bytes: &mut [u8], values: impl IntoIterator<Item = f32>) {
    for (chunk, value) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(values) {
        chunk.copy_from_slice(&value.to_ne_bytes());
    }
}

fn draw_frame(
    gpu: &Gpu,
    pipelines: &Pipelines,
    target: &wgpu::TextureView,
    pixels_per_dp: f32,
    draw: &DrawList,
) {
    let glass = &pipelines.glass;
    let screen_px = glass.screen_px();
    let [whole, ..] = glass.bands();
    let [whole_view, ..] = &pipelines.views;
    let window = |band: &Band| Window::new(screen_px, &band.rows, pixels_per_dp, draw);
    let [r, g, b] = draw.sky_linear.map(f64::from);
    let sky_color = wgpu::Color { r, g, b, a: 1.0 };
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    let behind_glass = || {
        pipelines
            .views
            .iter()
            .zip(glass.bands())
            .skip(1)
            .filter(|(_, band)| !band.rows.is_empty())
    };
    if behind_glass().next().is_some() {
        let mut pass = begin_pass(&mut encoder, glass.sky(), sky_color);
        for (view, band) in behind_glass() {
            let cover = Cover::none(screen_px);
            pipelines.draw_sky(&mut pass, view, band, &window(band), &cover, draw);
        }
    }
    glass.soften(&mut encoder);
    {
        let mut pass = begin_pass(&mut encoder, target, sky_color);
        let cover = Cover::behind(&draw.lenses, screen_px);
        if glass.is_copied() {
            cover.beside(&whole.rows, |area| {
                area.keep(&mut pass);
                glass.copy(&mut pass);
            });
            let [width_px, height_px] = screen_px;
            pass.set_scissor_rect(0, 0, width_px, height_px);
        } else {
            pipelines.draw_sky(&mut pass, whole_view, whole, &window(whole), &cover, draw);
        }
        glass.draw(&mut pass);
    }
    gpu.queue.submit([encoder.finish()]);
}

fn begin_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    clear: wgpu::Color,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(clear),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..wgpu::RenderPassDescriptor::default()
    })
}

fn texture_layout(device: &wgpu::Device, label: &str) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    })
}

fn texture_group(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::BindGroupLayout,
    view: &wgpu::TextureView,
    address_mode_u: wgpu::AddressMode,
) -> wgpu::BindGroup {
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some(label),
        address_mode_u,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        ..wgpu::SamplerDescriptor::default()
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    })
}

type Pipeline = LazyCell<wgpu::RenderPipeline, Box<dyn FnOnce() -> wgpu::RenderPipeline + Send>>;

fn create_pipeline(
    device: &wgpu::Device,
    label: &'static str,
    bind_group_layouts: &[Option<&wgpu::BindGroupLayout>],
    shader: Shader,
    buffers: &[Option<wgpu::VertexBufferLayout<'static>>],
    target: wgpu::ColorTargetState,
) -> Pipeline {
    let strip = wgpu::PrimitiveTopology::TriangleStrip;
    create_pipeline_of(
        strip,
        device,
        label,
        bind_group_layouts,
        shader,
        buffers,
        target,
    )
}

fn create_pipeline_of(
    topology: wgpu::PrimitiveTopology,
    device: &wgpu::Device,
    label: &'static str,
    bind_group_layouts: &[Option<&wgpu::BindGroupLayout>],
    shader: Shader,
    buffers: &[Option<wgpu::VertexBufferLayout<'static>>],
    target: wgpu::ColorTargetState,
) -> Pipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts,
        immediate_size: 0,
    });
    let (owned_device, buffers) = (device.clone(), buffers.to_vec());
    let pipeline = Pipeline::new(Box::new(move || {
        let [vertex, fragment] = shader.modules(&owned_device, label);
        owned_device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &vertex,
                entry_point: Some(shader::VERTEX_MAIN),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &buffers,
            },
            primitive: wgpu::PrimitiveState {
                topology,
                ..wgpu::PrimitiveState::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &fragment,
                entry_point: Some(shader::FRAGMENT_MAIN),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(target)],
            }),
            multiview_mask: None,
            cache: None,
        })
    }));
    if shader::are_ready_made(device) {
        LazyCell::force(&pipeline);
    }
    pipeline
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: [f32; 3] = [1.0, 1.0, 1.0];
    const BOTH_BACKENDS: [Backend; 2] = [Backend::Vulkan, Backend::Gles];

    const STILL: StarMotion = StarMotion {
        earth_beta: [0.0; 3],
        years: 0.0,
    };

    const IDENTITY: Camera = Camera {
        view_from_icrs: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        fov_rad: std::f32::consts::PI,
        zenith_view: [0.0, 0.0, -1.0],
    };

    fn point(direction: [f32; 3], size_dp: f32) -> PointInstance {
        PointInstance {
            direction,
            color_linear: WHITE,
            motion_rad_per_year: [0.0; 3],
            moves: false,
            v_mag: 6.0 - 10.0 * size_dp.log10(),
        }
    }

    pub(crate) fn empty() -> DrawList {
        list(IDENTITY, &[])
    }

    fn list(camera: Camera, bodies: &[PointInstance]) -> DrawList {
        DrawList {
            camera,
            star_motion: STILL,
            bodies: bodies.to_vec(),
            faint_stars: Vec::new(),
            faint_version: 0,
            galaxies: Vec::new(),
            galaxy_version: 0,
            discs: Vec::new(),
            labels: Vec::new(),
            sky_linear: [0.0; 3],
            sun: None,
            ground_linear: [0.0; 3],
            limit_mag: 8.0,
            full_brightness_mag: 6.0,
            arcs: Vec::new(),
            line_alpha: 0.0,
            figure: None,
            milky_way_alpha: 0.0,
            deep_sky_count: 0,
            deep_sky_alpha: 1.0,
            deep_sky_limit_mag: 10.0,
            atmosphere: 1.0,
            ground_level: 0.0,
            line_reach: 1.0,
            grid: 0.0,
            night: 0.0,
            lenses: Vec::new(),
            glass_shade: 0.0,
            glass_solid: false,
        }
    }

    const LABEL_RECT: AtlasRect = AtlasRect {
        x_px: 0,
        y_px: 0,
        width_px: 8,
        height_px: 4,
    };

    fn label(direction: [f32; 3], ink_linear: f32) -> LabelInstance {
        LabelInstance {
            direction,
            offset_px: [0.0, 0.0],
            size_px: [8.0, 4.0],
            atlas_px: [0.0, 0.0],
            ink_linear: [ink_linear; 3],
            alpha: 1.0,
        }
    }

    fn labelled(label: LabelInstance) -> DrawList {
        DrawList {
            labels: vec![label],
            ..list(IDENTITY, &[])
        }
    }

    enum Upload<'a> {
        Label(AtlasRect, &'a [u8]),
        Map(usize, [u32; 2], &'a [u8]),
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
            stars(points),
            &[],
            draw,
        )
    }

    fn render_line(backend: Backend, size_px: u32, line: LineInstance, draw: &DrawList) -> Vec<u8> {
        render_offscreen_as(
            backend,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            [size_px, size_px],
            2.0,
            Geometry {
                points: &[],
                lines: &[line],
                deep_sky: &[],
            },
            &[],
            draw,
        )
        .unwrap()
    }

    fn line(from: [f32; 3], to: [f32; 3]) -> LineInstance {
        LineInstance {
            from,
            from_motion_rad_per_year: [0.0; 3],
            to,
            to_motion_rad_per_year: [0.0; 3],
            constellation: 0,
        }
    }

    const UNSEEN: LineInstance = LineInstance {
        from: [0.0, 0.0, 1.0],
        to: [0.0, 0.0, 1.0],
        from_motion_rad_per_year: [0.0; 3],
        to_motion_rad_per_year: [0.0; 3],
        constellation: 0,
    };

    fn lined(fov_deg: f32) -> DrawList {
        DrawList {
            line_alpha: 1.0,
            figure: Some(0),
            atmosphere: 0.0,
            ground_level: -1.0,
            ..list(
                Camera {
                    fov_rad: fov_deg.to_radians(),
                    ..IDENTITY
                },
                &[],
            )
        }
    }

    fn stars(points: &[PointInstance]) -> Geometry<'_> {
        Geometry {
            points,
            lines: &[],
            deep_sky: &[],
        }
    }

    fn is_black(image: &[u8]) -> bool {
        image.as_chunks::<4>().0.iter().all(|p| p[..3] == [0; 3])
    }

    fn render_offscreen_as(
        backend: Backend,
        format: wgpu::TextureFormat,
        [width_px, height_px]: [u32; 2],
        pixels_per_dp: f32,
        geometry: Geometry<'_>,
        uploads: &[Upload<'_>],
        draw: &DrawList,
    ) -> Result<Vec<u8>, RenderError> {
        check_pixels_per_dp(pixels_per_dp)?;
        let (gpu, _) = open_gpu(backend, &|_| Ok(None))?;
        let mut pipelines = Pipelines::new(
            &gpu.device,
            &gpu.queue,
            format,
            [width_px, height_px],
            geometry,
        )?;
        for upload in uploads {
            match *upload {
                Upload::Label(rect, alpha) => {
                    pipelines
                        .labels
                        .upload(&gpu.device, &gpu.queue, rect, alpha)?;
                }
                Upload::Map(slot, [width_px, height_px], rgba) => {
                    let smaller = SmallerMaps::new([width_px, height_px], rgba)?;
                    pipelines
                        .discs
                        .upload(&gpu.device, &gpu.queue, slot, rgba, &smaller)?;
                }
            }
        }
        pipelines.write(&gpu.device, &gpu.queue, pixels_per_dp, draw)?;
        Ok(read_frame(
            &gpu,
            &pipelines,
            format,
            [width_px, height_px],
            pixels_per_dp,
            draw,
        ))
    }

    fn read_frame(
        gpu: &Gpu,
        pipelines: &Pipelines,
        format: wgpu::TextureFormat,
        [width_px, height_px]: [u32; 2],
        pixels_per_dp: f32,
        draw: &DrawList,
    ) -> Vec<u8> {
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
            texture_binding_view_dimension: None,
        });
        let target = texture.create_view(&wgpu::TextureViewDescriptor::default());
        draw_frame(gpu, pipelines, &target, pixels_per_dp, draw);

        let bytes_per_row = (width_px * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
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
        readback
            .slice(..)
            .get_mapped_range()
            .unwrap()
            .chunks(bytes_per_row as usize)
            .flat_map(|row| &row[..(width_px * 4) as usize])
            .copied()
            .collect()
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
    fn a_star_is_as_bright_on_every_target_by_day_and_night() {
        let grey = PointInstance {
            direction: [0.0, 0.0, -1.0],
            color_linear: [0.5, 0.5, 0.5],
            motion_rad_per_year: [0.0; 3],
            moves: false,
            v_mag: 0.0,
        };
        for backend in BOTH_BACKENDS {
            for format in [
                wgpu::TextureFormat::Rgba8UnormSrgb,
                wgpu::TextureFormat::Rgba8Unorm,
            ] {
                for night in [0.0, 1.0] {
                    let draw = DrawList {
                        night,
                        ..list(IDENTITY, &[])
                    };
                    let image = render_offscreen_as(
                        backend,
                        format,
                        [64, 64],
                        1.0,
                        stars(&[grey]),
                        &[],
                        &draw,
                    )
                    .unwrap();
                    let red = pixel(&image, 64, 32, 32)[0];
                    assert!((187..=189).contains(&red), "{backend:?} {format:?}: {red}");
                }
            }
        }
    }

    #[test]
    fn sky_colour_is_the_same_on_srgb_and_linear_targets() {
        let draw = DrawList {
            sky_linear: [0.16, 0.32, 0.75],
            ..list(IDENTITY, &[])
        };
        for backend in BOTH_BACKENDS {
            for format in [
                wgpu::TextureFormat::Rgba8UnormSrgb,
                wgpu::TextureFormat::Rgba8Unorm,
            ] {
                let image =
                    render_offscreen_as(backend, format, [64, 64], 1.0, stars(&[]), &[], &draw)
                        .unwrap();
                let sky = pixel(&image, 64, 32, 32);
                assert!(
                    sky.iter()
                        .zip([111, 153, 225, 255])
                        .all(|(actual, expected)| actual.abs_diff(expected) <= 1),
                    "{backend:?} {format:?}: {sky:?}"
                );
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
            zenith_view: [0.0, 1.0, 0.0],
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
    fn rotation_brings_a_point_to_the_centre() {
        let camera = Camera {
            view_from_icrs: [[0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [-1.0, 0.0, 0.0]],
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
        let draw = DrawList {
            ground_linear: [0.012, 0.010, 0.008],
            ..list(camera, &[])
        };
        for backend in BOTH_BACKENDS {
            let image = render_offscreen(backend, 64, 64, 1.0, &[], &draw).unwrap();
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
    fn a_later_full_brightness_makes_faint_stars_larger_and_brighter() {
        let faint = PointInstance {
            v_mag: 9.0,
            ..point([0.0, 0.0, -1.0], 1.0)
        };
        for backend in BOTH_BACKENDS {
            let [wide, close] = [6.0, 10.0].map(|full_brightness_mag| {
                let draw = DrawList {
                    limit_mag: 12.0,
                    full_brightness_mag,
                    ..list(IDENTITY, &[])
                };
                render_offscreen(backend, 64, 64, 8.0, &[faint], &draw).unwrap()
            });
            let lit = |image: &[u8]| (0..64).filter(|&x| pixel(image, 64, x, 32)[0] > 0).count();
            assert_eq!(pixel(&close, 64, 32, 32)[0], 255, "{backend:?}");
            assert!(pixel(&wide, 64, 32, 32)[0] < 90, "{backend:?}");
            assert!(lit(&close) > lit(&wide), "{backend:?}");
        }
    }

    #[test]
    fn a_new_version_replaces_the_faint_stars() {
        let at = |x: f32, version| DrawList {
            faint_stars: vec![point([x, 0.0, -(1.0 - x * x).sqrt()], 6.0).packed()],
            faint_version: version,
            ..list(IDENTITY, &[])
        };
        for backend in BOTH_BACKENDS {
            let (gpu, _) = open_gpu(backend, &|_| Ok(None)).unwrap();
            let format = wgpu::TextureFormat::Rgba8UnormSrgb;
            let mut pipelines =
                Pipelines::new(&gpu.device, &gpu.queue, format, [64, 64], stars(&[])).unwrap();
            let mut left_and_middle = |draw: &DrawList| {
                pipelines.write(&gpu.device, &gpu.queue, 1.0, draw).unwrap();
                let image = read_frame(&gpu, &pipelines, format, [64, 64], 1.0, draw);
                [16, 32].map(|x| pixel(&image, 64, x, 32)[0] > 200)
            };
            let left = -2.0 * 0.484 / (1.0 + 0.484 * 0.484);
            assert_eq!(left_and_middle(&at(0.0, 1)), [false, true], "{backend:?}");
            assert_eq!(left_and_middle(&at(left, 1)), [false, true], "{backend:?}");
            assert_eq!(left_and_middle(&at(left, 2)), [true, false], "{backend:?}");
            let none = DrawList {
                faint_version: 3,
                ..list(IDENTITY, &[])
            };
            assert_eq!(left_and_middle(&none), [false, false], "{backend:?}");
        }
    }

    #[test]
    fn point_fainter_than_the_limit_is_hidden() {
        let faint = PointInstance {
            v_mag: 8.5,
            ..point([0.0, 0.0, -1.0], 8.0)
        };
        for backend in BOTH_BACKENDS {
            let image =
                render_offscreen(backend, 64, 64, 1.0, &[faint], &list(IDENTITY, &[])).unwrap();
            assert_eq!(pixel(&image, 64, 32, 32), [0, 0, 0, 255], "{backend:?}");
        }
    }

    fn red_at(backend: Backend, true_altitude_deg: f32, v_mag: f32) -> u8 {
        red_in(backend, true_altitude_deg, v_mag, true)
    }

    fn red_in(backend: Backend, true_altitude_deg: f32, v_mag: f32, atmosphere: bool) -> u8 {
        let (sin_altitude, cos_altitude) = true_altitude_deg.to_radians().sin_cos();
        let camera = Camera {
            fov_rad: 20.0_f32.to_radians(),
            zenith_view: [0.0, cos_altitude, -sin_altitude],
            ..IDENTITY
        };
        let star = PointInstance {
            v_mag,
            ..point([0.0, 0.0, -1.0], 1.0)
        };
        let draw = DrawList {
            atmosphere: f32::from(atmosphere),
            ground_level: if true_altitude_deg >= 0.0 { 0.0 } else { -1.0 },
            ..list(camera, &[])
        };
        let image = render_offscreen(backend, 64, 64, 8.0, &[star], &draw).unwrap();
        pixel(&image, 64, 32, 31)[0]
    }

    #[test]
    fn without_an_atmosphere_the_horizon_dims_nothing() {
        for backend in BOTH_BACKENDS {
            let with = red_in(backend, 2.0, 6.0, true);
            let without = red_in(backend, 2.0, 6.0, false);
            assert!(with < 100, "{backend:?}: {with}");
            assert!(without > 250, "{backend:?}: {without}");
        }
    }

    #[test]
    fn dimming_is_mirrored_below_the_horizon() {
        for backend in BOTH_BACKENDS {
            let low = red_in(backend, -2.0, 6.0, true);
            let deep = red_in(backend, -60.0, 6.0, true);
            assert!(low < 100, "{backend:?}: {low}");
            assert!(deep > 230, "{backend:?}: {deep}");
        }
    }

    #[test]
    fn the_atmosphere_moves_nothing() {
        let camera = Camera {
            fov_rad: 2.0_f32.to_radians(),
            zenith_view: [0.0, 1.0, 0.0],
            ..IDENTITY
        };
        let star = PointInstance {
            v_mag: -20.0,
            ..point([0.0, 0.0, -1.0], 4.0)
        };
        for backend in BOTH_BACKENDS {
            let [with, without] = [true, false].map(|atmosphere| {
                let draw = DrawList {
                    atmosphere: f32::from(atmosphere),
                    ground_level: -1.0,
                    ..list(camera, &[])
                };
                render_offscreen(backend, 64, 64, 1.0, &[star], &draw).unwrap()
            });
            assert!(pixel(&with, 64, 32, 32)[0] < 50, "{backend:?}");
            assert!(with == without, "{backend:?}");
        }
    }

    #[test]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the renderer takes f32 unit vectors"
    )]
    fn refraction_lifts_a_star_as_far_as_astro_says() {
        for altitude_deg in [-0.5_f64, 0.0, 2.0, 10.0, 45.0] {
            let lift_rad = astro::refraction_rad(altitude_deg.to_radians());
            let (sin_alt, cos_alt) = (altitude_deg.to_radians() + lift_rad).sin_cos();
            let (sin_lift, cos_lift) = lift_rad.sin_cos();
            let camera = Camera {
                fov_rad: 1.0_f32.to_radians(),
                zenith_view: [0.0, cos_alt as f32, -sin_alt as f32],
                ..IDENTITY
            };
            let star = PointInstance {
                v_mag: -20.0,
                ..point([0.0, -sin_lift as f32, -cos_lift as f32], 8.0)
            };
            for backend in BOTH_BACKENDS {
                let draw = DrawList {
                    ground_level: -1.0,
                    ..list(camera, &[])
                };
                let image = render_offscreen(backend, 64, 64, 1.0, &[star], &draw).unwrap();
                let mut sums = [0.0; 3];
                for (x, y) in (0..64_u32).flat_map(|y| (0..64_u32).map(move |x| (x, y))) {
                    let light = f64::from(pixel(&image, 64, x, y)[0]);
                    sums = [
                        sums[0] + light,
                        sums[1] + light * f64::from(x),
                        sums[2] + light * f64::from(y),
                    ];
                }
                let centre = [sums[1] / sums[0], sums[2] / sums[0]];
                assert!(
                    centre.iter().all(|at| (at - 31.5).abs() < 0.2),
                    "{backend:?} at {altitude_deg} deg: {centre:?}"
                );
            }
        }
    }

    #[test]
    fn without_a_ground_the_sky_continues_below_the_horizon() {
        let camera = Camera {
            zenith_view: [0.0, 1.0, 0.0],
            ..IDENTITY
        };
        let draw = DrawList {
            ground_linear: [0.012, 0.010, 0.008],
            ground_level: -1.0,
            ..list(camera, &[])
        };
        for backend in BOTH_BACKENDS {
            let image = render_offscreen(backend, 64, 64, 1.0, &[], &draw).unwrap();
            assert_eq!(pixel(&image, 64, 32, 60), [0, 0, 0, 255], "{backend:?}");
        }
    }

    #[test]
    fn bright_point_near_the_horizon_stays_bright() {
        for backend in BOTH_BACKENDS {
            let red = red_at(backend, 1.7, 0.0);
            assert!(red > 250, "{backend:?}: {red}");
        }
    }

    #[test]
    fn faint_point_near_the_horizon_is_dimmed() {
        for backend in BOTH_BACKENDS {
            for (v_mag, expected) in [(5.5, 196), (6.0, 148)] {
                let low = red_at(backend, 9.91, v_mag);
                assert!(low.abs_diff(expected) <= 4, "{backend:?} V {v_mag}: {low}");
            }
            let zenith = red_at(backend, 90.0, 6.0);
            assert!(zenith > 250, "{backend:?}: {zenith}");
        }
    }

    #[test]
    fn too_many_bodies_are_rejected() {
        let draw = list(IDENTITY, &[point([0.0, 0.0, -1.0], 8.0); MAX_BODIES + 1]);
        assert!(matches!(
            points::pack_bodies(&draw.bodies),
            Err(RenderError::InvalidArgument { .. })
        ));
    }

    #[test]
    fn packed_points_carry_every_value() {
        let star = PointInstance {
            direction: [0.6, -0.48, 0.64],
            color_linear: [1.0, 0.25, 0.0],
            motion_rad_per_year: [1e-6, -2e-6, 5.05e-5],
            moves: true,
            v_mag: -1.46,
        };
        let packed = star.packed();
        let placed = points::placed(&packed);
        assert_eq!(placed.direction, star.direction);
        assert!((placed.mag - star.v_mag).abs() < 1e-6, "{placed:?}");
        for (value, expected) in placed
            .motion_rad_per_year
            .iter()
            .zip(star.motion_rad_per_year)
        {
            assert!((value - expected).abs() < 8e-10, "{placed:?}");
        }
        let color = |point: &PointInstance| {
            let bytes = point.packed();
            u32::from_ne_bytes([bytes[12], bytes[13], bytes[14], bytes[15]])
        };
        assert_eq!(color(&star), 1023 | 256 << 10 | 1 << 30);
        let still = PointInstance {
            moves: false,
            ..star
        };
        assert_eq!(color(&still), 1023 | 256 << 10);
    }

    #[test]
    fn values_past_the_range_are_held_at_its_end() {
        let star = PointInstance {
            color_linear: [2.0, -1.0, f32::NAN],
            motion_rad_per_year: [1.0, -1.0, 0.0],
            v_mag: 99.0,
            ..point([0.0, 0.0, -1.0], 1.0)
        };
        let placed = points::placed(&star.packed());
        assert!((placed.mag - 32.767).abs() < 1e-5, "{placed:?}");
        let [east, north, _] = placed.motion_rad_per_year;
        assert!((east - 5.1e-5).abs() < 1e-10, "{placed:?}");
        assert!((north + 5.1e-5).abs() < 1e-10, "{placed:?}");
    }

    #[test]
    fn every_body_is_packed() {
        let bodies = [point([0.0, 0.0, -1.0], 1.0); MAX_BODIES];
        let (count, packed) = points::pack_bodies(&bodies).unwrap();
        assert_eq!(count as usize, MAX_BODIES);
        assert!((points::placed(&packed.last().unwrap()).mag - 6.0).abs() < f32::EPSILON);
    }

    const SKEWED: Camera = Camera {
        view_from_icrs: [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 9.0]],
        fov_rad: std::f32::consts::FRAC_PI_2,
        zenith_view: [0.1, 0.2, 0.3],
    };

    const DRIFTING: StarMotion = StarMotion {
        earth_beta: [1e-4, -2e-4, 3e-5],
        years: 10.5,
    };

    fn drifting() -> DrawList {
        DrawList {
            star_motion: DRIFTING,
            ..list(SKEWED, &[])
        }
    }

    #[test]
    fn uniforms_carry_daylight() {
        let night = view::uniform_values(200, 100, 2.0, &drifting());
        let day = view::uniform_values(
            200,
            100,
            2.0,
            &DrawList {
                sky_linear: [0.16, 0.32, 0.75],
                ground_linear: [0.1, 0.09, 0.07],
                limit_mag: -4.5,
                ..drifting()
            },
        );
        for index in 0..28 {
            assert!(
                (night[index] - day[index]).abs() < f32::EPSILON,
                "{index}: {} vs {}",
                night[index],
                day[index]
            );
        }
        for (value, expected) in day[28..].iter().zip([0.1, 0.09, 0.07, -4.5]) {
            assert!((value - expected).abs() < 1e-6, "{day:?}");
        }
    }

    #[test]
    fn uniforms_carry_star_motion() {
        let values = view::uniform_values(200, 100, 2.0, &drifting());
        let scale = 1.0 / (std::f32::consts::FRAC_PI_2 / 4.0).tan();
        let slice_10 = [
            200.0,
            100.0,
            2.0,
            0.0,
            scale / 2.0,
            scale,
            1.0,
            0.0,
            1.0,
            4.0,
            7.0,
            0.0,
            2.0,
            5.0,
            8.0,
            0.0,
            3.0,
            6.0,
            9.0,
            0.0,
            0.1,
            0.2,
            0.3,
            0.0,
        ];
        for (index, expected) in slice_10
            .iter()
            .chain(&[1e-4, -2e-4, 3e-5, 10.5])
            .enumerate()
        {
            assert!(
                (values[index] - expected).abs() < 1e-6,
                "{index}: {}",
                values[index]
            );
        }
    }

    #[test]
    fn moving_star_lands_at_its_moved_and_aberrated_direction() {
        let moving = PointInstance {
            motion_rad_per_year: [0.0, 5e-5, 0.0],
            moves: true,
            ..point([0.0, -0.1, -1.0], 8.0)
        };
        let draw = DrawList {
            star_motion: StarMotion {
                earth_beta: [0.6, 0.0, 0.0],
                years: 2000.0,
            },
            ..list(IDENTITY, &[])
        };
        for backend in BOTH_BACKENDS {
            let moved = render_offscreen(backend, 64, 64, 1.0, &[moving], &draw).unwrap();
            let expected =
                render_offscreen(backend, 64, 64, 1.0, &[point([0.6, 0.0, -0.8], 8.0)], &draw)
                    .unwrap();
            let differs = moved
                .iter()
                .zip(&expected)
                .filter(|(a, b)| a.abs_diff(**b) > 2)
                .count();
            assert_eq!(differs, 0, "{backend:?}");
            assert!(expected.iter().any(|&channel| channel > 200), "{backend:?}");
        }
    }

    #[test]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the renderer takes f32 unit vectors"
    )]
    fn stars_land_within_a_pixel_at_the_closest_zoom() {
        let unit = |v: [f64; 3]| v.map(|value| value / astro::dot(v, v).sqrt());
        let zenith = unit([0.3, -0.5, 0.8]);
        let [earth_beta, motion] = [[6e-5, -7e-5, 3e-5], [2e-6, -3e-6, 1e-6]];
        let (years, fov_rad) = (75.0, std::f64::consts::PI / 3600.0);
        let apparent = |position: [f64; 3]| {
            let star = astro::StarVectors {
                position,
                motion_rad_per_year: motion,
            };
            let moved = unit(astro::moved_direction(&star, years, earth_beta));
            let sin_alt = astro::dot(moved, zenith);
            let (sin_r, cos_r) = astro::refraction_rad(sin_alt.asin()).sin_cos();
            let cos_alt = (1.0 - sin_alt * sin_alt).sqrt();
            [0, 1, 2].map(|axis| {
                moved[axis] * cos_r + (zenith[axis] - sin_alt * moved[axis]) / cos_alt * sin_r
            })
        };
        for middle in [[0.6, 0.3, 0.5], [0.9, 0.2, -0.1]].map(unit) {
            let forward = apparent(middle);
            let right = unit(astro::cross(forward, zenith));
            let up = astro::cross(right, forward);
            let view_from_icrs = [right, up, forward.map(|value| -value)];
            let camera = Camera {
                view_from_icrs: view_from_icrs.map(|row| row.map(|value| value as f32)),
                fov_rad: fov_rad as f32,
                zenith_view: view_from_icrs.map(|row| astro::dot(row, zenith) as f32),
            };
            let positions: Vec<[f64; 3]> = (0..20)
                .map(|index| {
                    let [x, y] =
                        [index % 5 - 2, index / 5 - 2].map(|step| f64::from(step) * 1.6e-4);
                    unit([0, 1, 2].map(|axis| middle[axis] + x * right[axis] + y * up[axis]))
                })
                .collect();
            let points: Vec<PointInstance> = positions
                .iter()
                .map(|position| PointInstance {
                    motion_rad_per_year: motion.map(|value| value as f32),
                    moves: true,
                    v_mag: -20.0,
                    ..point(position.map(|value| value as f32), 12.0)
                })
                .collect();
            let draw = DrawList {
                star_motion: StarMotion {
                    earth_beta: earth_beta.map(|value| value as f32),
                    years: years as f32,
                },
                ground_level: -1.0,
                ..list(camera, &[])
            };
            for backend in BOTH_BACKENDS {
                let image = render_offscreen(backend, 1080, 1080, 1.0, &points, &draw).unwrap();
                for &position in &positions {
                    let [x, y, z] = view_from_icrs.map(|row| astro::dot(row, apparent(position)));
                    let scale_px = 540.0 / (fov_rad / 4.0).tan() / (1.0 - z);
                    let expected = [540.0 + scale_px * x, 540.0 - scale_px * y];
                    let mut sums = [0.0; 3];
                    for row in 0..1080_u32 {
                        for column in 0..1080_u32 {
                            let at = [f64::from(column) + 0.5, f64::from(row) + 0.5];
                            if (at[0] - expected[0]).hypot(at[1] - expected[1]) < 20.0 {
                                let red = f64::from(pixel(&image, 1080, column, row)[0]);
                                sums =
                                    [sums[0] + red, sums[1] + red * at[0], sums[2] + red * at[1]];
                            }
                        }
                    }
                    let off_px =
                        (sums[1] / sums[0] - expected[0]).hypot(sums[2] / sums[0] - expected[1]);
                    assert!(
                        off_px <= 1.0,
                        "{backend:?}: {off_px} px off at {expected:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn lines_stop_short_of_their_stars() {
        let (sin, cos) = 20.0_f32.to_radians().sin_cos();
        let figure = line([-sin, 0.0, -cos], [sin, 0.0, -cos]);
        for backend in BOTH_BACKENDS {
            let image = render_line(backend, 128, figure, &lined(90.0));
            for x in [51, 64, 77] {
                let [red, green, blue, _] = pixel(&image, 128, x, 64);
                assert!(
                    green > 140 && red < green && green < blue,
                    "{backend:?} {x}"
                );
            }
            for (x, y) in [(64, 58), (64, 70), (46, 64), (82, 64)] {
                assert_eq!(
                    pixel(&image, 128, x, y),
                    [0, 0, 0, 255],
                    "{backend:?} {x},{y}"
                );
            }
        }
    }

    #[test]
    fn a_short_line_does_not_turn_around() {
        let (sin, cos) = 3.0_f32.to_radians().sin_cos();
        let figure = line([-sin, 0.0, -cos], [sin, 0.0, -cos]);
        for backend in BOTH_BACKENDS {
            let image = render_line(backend, 128, figure, &lined(90.0));
            assert!(pixel(&image, 128, 64, 64)[1] > 140, "{backend:?}");
            for x in [60, 67] {
                assert_eq!(pixel(&image, 128, x, 64), [0, 0, 0, 255], "{backend:?} {x}");
            }
        }
    }

    #[test]
    fn the_selected_figure_stands_out() {
        let figure = line([-0.5, 0.0, -0.866], [0.5, 0.0, -0.866]);
        for backend in BOTH_BACKENDS {
            for (selected, expected) in [(None, 0.24_f32), (Some(0), 0.62), (Some(1), 0.13)] {
                let draw = DrawList {
                    figure: selected,
                    ..lined(90.0)
                };
                let [_, green, ..] = pixel(&render_line(backend, 64, figure, &draw), 64, 32, 32);
                assert!(
                    (f32::from(green) - expected * 255.0).abs() <= 6.0,
                    "{backend:?} {selected:?}: {green}"
                );
            }
        }
    }

    #[test]
    fn lines_fade_behind_a_panel() {
        let figure = line([-0.6, 0.0, -0.8], [0.6, 0.0, -0.8]);
        for backend in BOTH_BACKENDS {
            let seen = |kind| {
                let bare = DrawList {
                    lenses: vec![lens(kind, [96.0, 40.0, 176.0, 176.0])],
                    ..lined(90.0)
                };
                let empty = DrawList {
                    line_alpha: 0.0,
                    ..bare.clone()
                };
                let [with, without] =
                    [bare, empty].map(|draw| render_line(backend, 256, figure, &draw));
                [70, 180].map(|x| pixel(&with, 256, x, 128) != pixel(&without, 256, x, 128))
            };
            assert_eq!(seen(LensKind::Panel), [true, false], "{backend:?}");
            assert_eq!(seen(LensKind::Bar), [true, true], "{backend:?}");
        }
    }

    #[test]
    fn line_colour_is_the_same_on_srgb_and_linear_targets() {
        for backend in BOTH_BACKENDS {
            for format in [
                wgpu::TextureFormat::Rgba8UnormSrgb,
                wgpu::TextureFormat::Rgba8Unorm,
            ] {
                let image = render_offscreen_as(
                    backend,
                    format,
                    [64, 64],
                    8.0,
                    Geometry {
                        points: &[],
                        lines: &[line([-0.5, 0.0, -0.866], [0.5, 0.0, -0.866])],
                        deep_sky: &[],
                    },
                    &[],
                    &lined(90.0),
                )
                .unwrap();
                let lit = pixel(&image, 64, 32, 32);
                assert!(
                    lit.iter()
                        .zip([133, 160, 201])
                        .all(|(channel, expected)| channel.abs_diff(expected) <= 4),
                    "{backend:?} {format:?}: {lit:?}"
                );
            }
        }
    }

    #[test]
    fn line_ends_follow_moving_stars() {
        let moving = LineInstance {
            from_motion_rad_per_year: [0.0, 0.01, 0.0],
            ..line([0.0, -0.1, -1.0], [0.0, 0.6, -0.8])
        };
        let moved = line([0.6, 0.0, -0.8], [0.6, 0.48, -0.64]);
        let draw = DrawList {
            star_motion: StarMotion {
                earth_beta: [0.6, 0.0, 0.0],
                years: 10.0,
            },
            ..lined(180.0)
        };
        for backend in BOTH_BACKENDS {
            let actual = render_line(backend, 64, moving, &draw);
            let expected = render_line(backend, 64, moved, &lined(180.0));
            let differs = actual
                .iter()
                .zip(&expected)
                .filter(|(a, b)| a.abs_diff(**b) > 2)
                .count();
            assert_eq!(differs, 0, "{backend:?}");
            assert!(!is_black(&expected), "{backend:?}");
        }
    }

    #[test]
    fn line_follows_the_great_circle() {
        let (sin_centre, cos_centre) = 30.0_f32.to_radians().sin_cos();
        let from_centre = |azimuth_deg: f32| {
            let (sin_azimuth, cos_azimuth) = azimuth_deg.to_radians().sin_cos();
            let (north, up) = (cos_centre * cos_azimuth, sin_centre);
            [
                cos_centre * sin_azimuth,
                cos_centre * up - sin_centre * north,
                -(cos_centre * north + sin_centre * up),
            ]
        };
        let figure = line(from_centre(-60.0), from_centre(60.0));
        let scale = 1.0 / 30.0_f32.to_radians().tan();
        let expected_y = 128.0 * (1.0 - scale * (19.106_6_f32 / 2.0).to_radians().tan());
        for backend in BOTH_BACKENDS {
            let image = render_line(backend, 256, figure, &lined(120.0));
            let (mut weight, mut total) = (0.0, 0.0);
            for y in 0..256_u16 {
                let green = f32::from(pixel(&image, 256, 128, y.into())[1]);
                weight += green * (f32::from(y) + 0.5);
                total += green;
            }
            assert!(
                (weight / total - expected_y).abs() < 1.5,
                "{backend:?}: {} vs {expected_y}",
                weight / total
            );
        }
    }

    #[test]
    fn line_behind_the_viewer_leaves_no_streak() {
        let (sin, cos) = 20.0_f32.to_radians().sin_cos();
        for backend in BOTH_BACKENDS {
            for fov_deg in [10.0, 180.0] {
                for turn in 0..8_u8 {
                    let (dy, dx) = (f32::from(turn) * 45.0).to_radians().sin_cos();
                    for aside in [0.0, 1.0_f32.to_radians()] {
                        let end = |along: f32| {
                            [
                                along * dx - aside * dy,
                                along * dy + aside * dx,
                                (cos * cos - aside * aside).sqrt(),
                            ]
                        };
                        let image =
                            render_line(backend, 64, line(end(-sin), end(sin)), &lined(fov_deg));
                        assert!(is_black(&image), "{backend:?} {fov_deg} {turn} {aside}");
                    }
                }
            }
        }
    }

    fn arched(fov_deg: f32, arcs: &[ArcInstance]) -> DrawList {
        DrawList {
            line_alpha: 0.0,
            arcs: arcs.to_vec(),
            ..lined(fov_deg)
        }
    }

    const EQUATOR: ArcInstance = ArcInstance {
        centre: [0.0; 3],
        cosine: [0.0, 0.0, -1.0],
        sine: [1.0, 0.0, 0.0],
        half_span_rad: std::f32::consts::PI,
        dashes_per_rad: 0.0,
        first_dash: 0.0,
        dash_share: 1.0,
        alpha: 1.0,
        half_width_dp: 0.5,
        refracted: false,
    };

    fn draw_arcs(backend: Backend, draw: &DrawList) -> Vec<u8> {
        render_offscreen(backend, 65, 65, 1.0, &[], draw).unwrap()
    }

    #[test]
    fn a_whole_circle_leaves_no_streak() {
        for backend in BOTH_BACKENDS {
            for fov_deg in [30.0, 180.0] {
                let image = draw_arcs(backend, &arched(fov_deg, &[EQUATOR]));
                for x in 0..65 {
                    assert!(
                        pixel(&image, 65, x, 32)[0] > 240,
                        "{backend:?} {fov_deg} {x}"
                    );
                    for y in (0..30).chain(35..65) {
                        assert_eq!(pixel(&image, 65, x, y)[0], 0, "{backend:?} {x} {y}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_small_circle_keeps_its_height() {
        let (sin, cos) = 20.0_f32.to_radians().sin_cos();
        let arc = ArcInstance {
            centre: [0.0, sin, 0.0],
            cosine: [0.0, 0.0, -cos],
            sine: [cos, 0.0, 0.0],
            ..EQUATOR
        };
        for backend in BOTH_BACKENDS {
            let image = draw_arcs(backend, &arched(90.0, &[arc]));
            let up_px = 10.0_f32.to_radians().tan() / 22.5_f32.to_radians().tan() * 32.5;
            assert!((18.0..19.0).contains(&(32.5 - up_px)));
            assert!(pixel(&image, 65, 32, 18)[0] > 100, "{backend:?}");
            assert_eq!(pixel(&image, 65, 32, 32)[0], 0, "{backend:?}");
        }
    }

    #[test]
    fn dashes_share_the_line_with_gaps() {
        let arc = ArcInstance {
            dashes_per_rad: 12.0,
            dash_share: 0.4,
            ..EQUATOR
        };
        for backend in BOTH_BACKENDS {
            let image = draw_arcs(backend, &arched(30.0, &[arc]));
            let lit: u32 = (0..65)
                .map(|x| u32::from(pixel(&image, 65, x, 32)[0] > 128))
                .sum();
            assert!((18..=34).contains(&lit), "{backend:?}: {lit}");
        }
    }

    #[test]
    fn the_ground_covers_grids() {
        for backend in BOTH_BACKENDS {
            for (ground, lit) in [(true, false), (false, true)] {
                let mut draw = arched(90.0, &[EQUATOR]);
                draw.ground_level = if ground { 0.0 } else { -1.0 };
                draw.camera.zenith_view = [0.0, 0.8, 0.6];
                assert_eq!(!is_black(&draw_arcs(backend, &draw)), lit, "{backend:?}");
            }
        }
    }

    #[test]
    fn lines_are_stronger_beside_a_grid() {
        for backend in BOTH_BACKENDS {
            let brightness = |arcs: &[ArcInstance]| {
                let draw = DrawList {
                    figure: None,
                    arcs: arcs.to_vec(),
                    grid: if arcs.is_empty() { 0.0 } else { 1.0 },
                    ..lined(90.0)
                };
                let line = line([-0.5, 0.0, -0.866], [0.5, 0.0, -0.866]);
                pixel(&render_line(backend, 65, line, &draw), 65, 32, 32)[1]
            };
            let faraway = ArcInstance {
                cosine: [0.0, 0.0, 1.0],
                half_span_rad: 0.1,
                ..EQUATOR
            };
            assert!((58..=64).contains(&brightness(&[])), "{backend:?}");
            assert!((88..=95).contains(&brightness(&[faraway])), "{backend:?}");
        }
    }

    #[test]
    fn line_alpha_zero_draws_nothing() {
        let draw = DrawList {
            line_alpha: 0.0,
            ..lined(90.0)
        };
        for backend in BOTH_BACKENDS {
            let image = render_line(
                backend,
                64,
                line([-0.6, 0.0, -0.8], [0.6, 0.0, -0.8]),
                &draw,
            );
            assert!(is_black(&image), "{backend:?}");
        }
    }

    #[test]
    fn a_line_is_drawn_from_one_star_to_the_other() {
        let half = DrawList {
            line_reach: 0.5,
            ..lined(90.0)
        };
        let figure = line([-0.6, 0.0, -0.8], [0.6, 0.0, -0.8]);
        for backend in BOTH_BACKENDS {
            let image = render_line(backend, 64, figure, &half);
            let whole = render_line(backend, 64, figure, &lined(90.0));
            assert!(pixel(&image, 64, 20, 32)[1] > 60, "{backend:?}");
            assert!(pixel(&image, 64, 44, 32)[1] < 4, "{backend:?}");
            assert!(pixel(&whole, 64, 44, 32)[1] > 60, "{backend:?}");
        }
    }

    #[test]
    fn the_ground_sinks_below_the_horizon() {
        let camera = Camera {
            zenith_view: [0.0, 1.0, 0.0],
            ..IDENTITY
        };
        let draw = DrawList {
            ground_level: -(20.0_f32.to_radians().sin()),
            ground_linear: [1.0; 3],
            ..list(camera, &[])
        };
        for backend in BOTH_BACKENDS {
            let image = render_line(backend, 64, UNSEEN, &draw);
            assert_eq!(pixel(&image, 64, 32, 36)[1], 0, "{backend:?}");
            assert_eq!(pixel(&image, 64, 32, 62)[1], 255, "{backend:?}");
        }
    }

    #[test]
    fn red_mode_blends_in() {
        for backend in BOTH_BACKENDS {
            let [day, middle, night] = [0.0, 0.5, 1.0].map(|night| {
                let draw = DrawList {
                    night,
                    sky_linear: [0.5; 3],
                    ground_level: -1.0,
                    ..list(IDENTITY, &[])
                };
                pixel(&render_line(backend, 64, UNSEEN, &draw), 64, 32, 32)[1]
            });
            assert!(day > middle && middle > night && night == 0, "{backend:?}");
        }
    }

    #[test]
    fn ground_covers_lines_below_the_horizon() {
        let mut draw = lined(90.0);
        draw.ground_level = 0.0;
        draw.camera.zenith_view = [0.0, 1.0, 0.0];
        let figure = line([-0.3, -0.3, -0.905_5], [0.3, -0.3, -0.905_5]);
        for backend in BOTH_BACKENDS {
            assert!(
                is_black(&render_line(backend, 64, figure, &draw)),
                "{backend:?}"
            );
            draw.ground_level = -1.0;
            assert!(
                !is_black(&render_line(backend, 64, figure, &draw)),
                "{backend:?}"
            );
            draw.ground_level = 0.0;
        }
    }

    #[test]
    fn uniforms_carry_line_alpha() {
        let draw = DrawList {
            line_alpha: 0.6,
            ..drifting()
        };
        let values = view::uniform_values(200, 100, 2.0, &draw);
        assert!((values[7] - 0.6).abs() < f32::EPSILON, "{values:?}");
    }

    #[test]
    fn label_draws_its_atlas_rect() {
        let draw = labelled(label([0.0, 0.0, -1.0], 1.0));
        for backend in BOTH_BACKENDS {
            let image = render_offscreen_as(
                backend,
                wgpu::TextureFormat::Rgba8UnormSrgb,
                [64, 64],
                1.0,
                stars(&[]),
                &[Upload::Label(LABEL_RECT, &[255; 64])],
                &draw,
            )
            .unwrap();
            let inside = pixel(&image, 64, 35, 33);
            assert!(inside.iter().all(|&c| c >= 250), "{backend:?}: {inside:?}");
            assert_eq!(pixel(&image, 64, 31, 31), [0, 0, 0, 255], "{backend:?}");
            assert_eq!(pixel(&image, 64, 41, 33), [0, 0, 0, 255], "{backend:?}");
        }
    }

    #[test]
    fn label_alpha_blends_over_stars() {
        let red = PointInstance {
            direction: [0.0, 0.0, -1.0],
            color_linear: [1.0, 0.0, 0.0],
            motion_rad_per_year: [0.0; 3],
            moves: false,
            v_mag: 0.0,
        };
        let draw = labelled(LabelInstance {
            alpha: 0.5,
            ..label([0.0, 0.0, -1.0], 1.0)
        });
        for backend in BOTH_BACKENDS {
            let image = render_offscreen_as(
                backend,
                wgpu::TextureFormat::Rgba8UnormSrgb,
                [64, 64],
                1.0,
                stars(&[red]),
                &[Upload::Label(LABEL_RECT, &[255, 0].repeat(32))],
                &draw,
            )
            .unwrap();
            let [red, _, blue, _] = pixel(&image, 64, 32, 32);
            assert!(red >= 250, "{backend:?}: {red}");
            assert!((180..=196).contains(&blue), "{backend:?}: {blue}");
        }
    }

    #[test]
    fn a_halo_darkens_the_sky_behind_white_ink_only() {
        for backend in BOTH_BACKENDS {
            let behind = |ink_linear| {
                let draw = DrawList {
                    sky_linear: [0.5; 3],
                    ground_level: -1.0,
                    ..labelled(label([0.0, 0.0, -1.0], ink_linear))
                };
                let halo = [0, 255].repeat(32);
                let image = render_offscreen_as(
                    backend,
                    wgpu::TextureFormat::Rgba8UnormSrgb,
                    [64, 64],
                    1.0,
                    stars(&[]),
                    &[Upload::Label(LABEL_RECT, &halo)],
                    &draw,
                )
                .unwrap();
                pixel(&image, 64, 35, 33)[0]
            };
            assert!((70..=84).contains(&behind(1.0)), "{backend:?}");
            assert!((186..=190).contains(&behind(0.0)), "{backend:?}");
        }
    }

    #[test]
    fn label_behind_the_camera_is_hidden() {
        let draw = labelled(label([0.0, 0.0, 1.0], 1.0));
        for backend in BOTH_BACKENDS {
            let image = render_offscreen_as(
                backend,
                wgpu::TextureFormat::Rgba8UnormSrgb,
                [64, 64],
                1.0,
                stars(&[]),
                &[Upload::Label(LABEL_RECT, &[255; 64])],
                &draw,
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
    fn labels_stay_when_the_atlas_grows() {
        let draw = |atlas_px| {
            labelled(LabelInstance {
                atlas_px,
                ..label([0.0, 0.0, -1.0], 1.0)
            })
        };
        let texels: Vec<u8> = (0..64).map(|value| value * 4).collect();
        let first = || Upload::Label(LABEL_RECT, &texels);
        let low = AtlasRect {
            y_px: ATLAS_SIZE_PX - LABEL_RECT.height_px,
            ..LABEL_RECT
        };
        for backend in BOTH_BACKENDS {
            let render = |uploads: &[Upload<'_>], atlas_px| {
                render_offscreen_as(
                    backend,
                    wgpu::TextureFormat::Rgba8UnormSrgb,
                    [64, 64],
                    1.0,
                    stars(&[]),
                    uploads,
                    &draw(atlas_px),
                )
                .unwrap()
            };
            let expected = render(&[first()], [0.0, 0.0]);
            let grown = [first(), Upload::Label(low, &texels)];
            assert!(expected.iter().any(|&value| value > 100 && value < 255));
            assert_eq!(render(&grown, [0.0, 0.0]), expected, "{backend:?}");
            assert_eq!(
                render(&grown, [0.0, low.y_px as f32]),
                expected,
                "{backend:?}"
            );
        }
    }

    #[test]
    fn upload_rejects_bad_input() {
        let past_the_edge = AtlasRect {
            x_px: ATLAS_SIZE_PX - 4,
            ..LABEL_RECT
        };
        let empty = AtlasRect {
            width_px: 0,
            ..LABEL_RECT
        };
        for (rect, alpha) in [
            (LABEL_RECT, &[255; 63][..]),
            (past_the_edge, &[255; 64][..]),
            (empty, &[][..]),
        ] {
            assert!(
                matches!(
                    labels::check_upload(rect, alpha),
                    Err(RenderError::InvalidArgument { .. })
                ),
                "{rect:?}"
            );
        }
        assert!(labels::check_upload(LABEL_RECT, &[255; 64]).is_ok());
    }

    #[test]
    fn too_many_labels_are_rejected() {
        let labels = [label([0.0, 0.0, -1.0], 1.0); MAX_LABELS + 1];
        assert!(matches!(
            labels::label_bytes(&labels),
            Err(RenderError::InvalidArgument { .. })
        ));
    }

    #[test]
    fn close_names_glide_between_pixels() {
        let rect = AtlasRect {
            x_px: 0,
            y_px: 0,
            width_px: 8,
            height_px: 8,
        };
        let texels: Vec<u8> = (0..64)
            .flat_map(|i| [if (3..5).contains(&(i % 8)) { 255 } else { 0 }, 0])
            .collect();
        for backend in BOTH_BACKENDS {
            let light_px = |fov_deg: f32, shift_px: f32| {
                let fov_rad = fov_deg.to_radians();
                let rad_per_px = 4.0 * (fov_rad / 4.0).tan() / 64.0;
                let draw = DrawList {
                    camera: Camera {
                        fov_rad,
                        ..IDENTITY
                    },
                    ..labelled(LabelInstance {
                        offset_px: [-4.0, -4.0],
                        size_px: [8.0, 8.0],
                        ..label([(shift_px + 0.02) * rad_per_px, 0.0, -1.0], 1.0)
                    })
                };
                let image = render_offscreen_as(
                    backend,
                    wgpu::TextureFormat::Rgba8UnormSrgb,
                    [64, 64],
                    1.0,
                    stars(&[]),
                    &[Upload::Label(rect, &texels)],
                    &draw,
                )
                .unwrap();
                let light = (0..64_u8).map(|x| {
                    let red = f32::from(pixel(&image, 64, x.into(), 32)[0]) / 255.0;
                    (f32::from(x), red.powf(2.2))
                });
                light.clone().map(|(x, light)| x * light).sum::<f32>()
                    / light.map(|(_, light)| light).sum::<f32>()
            };
            for (fov_deg, shift_px, expected_px) in [
                (1.0, 0.25, 0.25),
                (1.0, 0.5, 0.5),
                (1.0, 0.75, 0.75),
                (10.1, 0.15, 0.0),
                (10.1, 0.3, 0.0),
                (10.1, 0.45, 0.0),
            ] {
                let moved_px = light_px(fov_deg, shift_px) - light_px(fov_deg, 0.0);
                assert!(
                    (moved_px - expected_px).abs() <= 0.06,
                    "{backend:?} {fov_deg}: {moved_px} for {shift_px}"
                );
            }
        }
    }

    #[test]
    fn label_snaps_to_whole_pixels() {
        let (qx, qy) = (0.25_f32, -0.125_f32);
        let r2 = qx * qx + qy * qy;
        let direction = [
            2.0 * qx / (1.0 + r2),
            2.0 * qy / (1.0 + r2),
            (r2 - 1.0) / (1.0 + r2),
        ];
        let rect = AtlasRect {
            x_px: 0,
            y_px: 0,
            width_px: 7,
            height_px: 4,
        };
        let alpha: Vec<u8> = (0..28)
            .flat_map(|i| [if i % 7 % 2 == 0 { 255 } else { 0 }, 0])
            .collect();
        let draw = labelled(LabelInstance {
            size_px: [7.0, 4.0],
            ..label(direction, 1.0)
        });
        for backend in BOTH_BACKENDS {
            let image = render_offscreen_as(
                backend,
                wgpu::TextureFormat::Rgba8UnormSrgb,
                [63, 63],
                1.0,
                stars(&[]),
                &[Upload::Label(rect, &alpha)],
                &draw,
            )
            .unwrap();
            for y in 34..=39 {
                for x in 38..=46 {
                    let lit = (35..=38).contains(&y) && (39..=45).contains(&x) && (x - 39) % 2 == 0;
                    let red = pixel(&image, 63, x, y)[0];
                    let expected = if lit { 250..=255 } else { 0..=5 };
                    assert!(expected.contains(&red), "{backend:?} ({x}, {y}): {red}");
                }
            }
        }
    }

    const POLE_UP: [[f32; 3]; 3] = [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    const POLE_AHEAD: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    const FROM_THE_VIEWER: [f32; 3] = [0.0, 0.0, 1.0];
    const NIGHT: [f32; 3] = [0.01, 0.01, 0.01];

    fn disc(body_from_disc: [[f32; 3]; 3], axis_ratio: f32, sun: [f32; 3]) -> DiscInstance {
        DiscInstance {
            centre_px: [64.0, 64.0],
            right_px: [40.0, 0.0],
            up_px: [0.0, -40.0],
            body_from_disc,
            axis_ratio,
            sun_body: body_from_disc.map(|row| row[0] * sun[0] + row[1] * sun[1] + row[2] * sun[2]),
            lit_linear: [0.5; 3],
            night_linear: NIGHT,
            alpha: 1.0,
            shading: Shading::Airless,
            map: None,
            ring: None,
        }
    }

    pub(crate) fn full_disc() -> DiscInstance {
        disc(POLE_UP, 1.0, FROM_THE_VIEWER)
    }

    fn with_discs(discs: &[DiscInstance]) -> DrawList {
        DrawList {
            discs: discs.to_vec(),
            ground_level: -1.0,
            ..list(IDENTITY, &[])
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the tests stay inside the 128 px target"
    )]
    fn red_px(image: &[u8], x: f32, y: f32) -> u8 {
        pixel(image, 128, x as u32, y as u32)[0]
    }

    fn red_around(
        backend: Backend,
        points: &[PointInstance],
        draw: &DrawList,
    ) -> impl Fn(f32, f32) -> u8 + use<> {
        let image = render_offscreen(backend, 128, 128, 1.0, points, draw).unwrap();
        move |right_px, up_px| red_px(&image, 64.0 + right_px, 64.0 - up_px)
    }

    #[test]
    fn full_disc_is_round_and_even() {
        for backend in BOTH_BACKENDS {
            let red = red_around(backend, &[], &with_discs(&[full_disc()]));
            let centre = red(0.0, 0.0);
            assert!((187..=190).contains(&centre), "{backend:?}: {centre}");
            for eighth in 0..8_u8 {
                let (up, right) = (f32::from(eighth) * std::f32::consts::FRAC_PI_4).sin_cos();
                let inside = red(36.0 * right, 36.0 * up);
                assert!(inside.abs_diff(centre) <= 3, "{backend:?}: {inside}");
                assert_eq!(red(42.0 * right, 42.0 * up), 0, "{backend:?}");
            }
        }
    }

    #[test]
    fn half_phase_lights_the_sunward_half() {
        let half = disc(POLE_UP, 1.0, [1.0, 0.0, 0.0]);
        for backend in BOTH_BACKENDS {
            let red = red_around(backend, &[], &with_discs(&[half]));
            assert!(red(20.0, 0.0) > 150, "{backend:?}: {}", red(20.0, 0.0));
            let night = red(-20.0, 0.0);
            assert!(night.abs_diff(25) <= 2, "{backend:?}: {night}");
        }
    }

    #[test]
    fn only_a_cloudy_disc_darkens_to_its_edge() {
        for backend in BOTH_BACKENDS {
            for (shading, darkens) in [
                (Shading::Airless, false),
                (Shading::Cloudy, true),
                (Shading::Glowing, false),
            ] {
                let draw = with_discs(&[DiscInstance {
                    shading,
                    ..full_disc()
                }]);
                let red = red_around(backend, &[], &draw);
                let [centre, edge] = [red(0.0, 0.0), red(36.0, 0.0)];
                assert_eq!(edge + 20 < centre, darkens, "{backend:?} {shading:?}");
            }
        }
    }

    #[test]
    fn flattened_disc_is_shorter_along_its_pole() {
        for backend in BOTH_BACKENDS {
            let upright = red_around(
                backend,
                &[],
                &with_discs(&[disc(POLE_UP, 0.9, FROM_THE_VIEWER)]),
            );
            assert!(upright(38.0, 0.0) > 150, "{backend:?}");
            assert!(upright(0.0, 34.0) > 150, "{backend:?}");
            assert_eq!(upright(0.0, 38.0), 0, "{backend:?}");
            let from_above = red_around(
                backend,
                &[],
                &with_discs(&[disc(POLE_AHEAD, 0.9, FROM_THE_VIEWER)]),
            );
            assert!(from_above(38.0, 0.0) > 150, "{backend:?}");
            assert!(from_above(0.0, 38.0) > 150, "{backend:?}");
        }
    }

    #[test]
    fn tilted_pole_turns_the_flattening() {
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let tilted = disc(
            [[0.0, 0.0, 1.0], [s, -s, 0.0], [s, s, 0.0]],
            0.9,
            FROM_THE_VIEWER,
        );
        for backend in BOTH_BACKENDS {
            let red = red_around(backend, &[], &with_discs(&[tilted]));
            assert_eq!(red(38.0 * s, 38.0 * s), 0, "{backend:?}");
            assert!(red(38.0 * s, -38.0 * s) > 150, "{backend:?}");
        }
    }

    #[test]
    fn night_side_hides_stars() {
        let new = disc(POLE_UP, 1.0, [0.0, 0.0, -1.0]);
        for backend in BOTH_BACKENDS {
            let star = [point([0.0, 0.0, -1.0], 8.0)];
            assert!(red_around(backend, &star, &with_discs(&[]))(0.0, 0.0) > 200);
            let hidden = red_around(backend, &star, &with_discs(&[new]))(0.0, 0.0);
            assert!(hidden.abs_diff(25) <= 2, "{backend:?}: {hidden}");
        }
    }

    fn sun_at(aside_deg: f32) -> SkySun {
        let (sin, cos) = aside_deg.to_radians().sin_cos();
        SkySun {
            direction_view: [sin, 0.0, -cos],
            low: 0.0,
        }
    }

    #[test]
    fn the_shader_and_the_formula_agree() {
        let base = [0.16_f32, 0.32, 0.75];
        for backend in BOTH_BACKENDS {
            for (sun_deg, low) in [(60.0_f32, 0.0), (30.0, 0.0), (5.0, 0.5), (-4.0, 0.6)] {
                let (sin, cos) = sun_deg.to_radians().sin_cos();
                let sun = [0.6 * cos, sin, -0.8 * cos];
                let draw = DrawList {
                    sun: Some(SkySun {
                        direction_view: sun,
                        low,
                    }),
                    sky_linear: base,
                    ground_level: -1.0,
                    ..horizon()
                };
                let image = render_offscreen(backend, 65, 65, 1.0, &[], &draw).unwrap();
                for (x, y) in (0..25_u32).map(|index| (index % 5 * 16, index / 5 * 16)) {
                    let [qx, qy] = [f64::from(x) - 32.0, 32.0 - f64::from(y)].map(|at| at / 32.5);
                    let r2 = qx * qx + qy * qy;
                    let ray = [2.0 * qx, 2.0 * qy, r2 - 1.0].map(|part| part / (1.0 + r2));
                    let cos_to_sun = (0..3).map(|axis| ray[axis] * f64::from(sun[axis])).sum();
                    let expected = sky_at(base.map(f64::from), low.into(), ray[1], cos_to_sun);
                    for (actual, expected) in pixel(&image, 65, x, y).iter().zip(expected) {
                        let actual = f64::from(*actual) / 255.0;
                        let encoded = 1.055 * expected.powf(1.0 / 2.4) - 0.055;
                        assert!(
                            (actual - encoded).abs() <= 2.0 / 255.0,
                            "{backend:?} {sun_deg} at {x}, {y}: {actual} for {encoded}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_sky_has_no_seam_without_a_ground() {
        for backend in BOTH_BACKENDS {
            let draw = DrawList {
                sun: Some(sun_at(20.0)),
                ground_level: -1.0,
                ..day_sky()
            };
            let image = render_offscreen(backend, 256, 256, 1.0, &[], &draw).unwrap();
            for x in [10, 128, 240] {
                let [above, below] = [127, 128].map(|y| pixel(&image, 256, x, y));
                assert!(
                    above.iter().zip(below).all(|(a, b)| a.abs_diff(b) <= 2),
                    "{backend:?} {x}: {above:?} {below:?}"
                );
            }
        }
    }

    #[test]
    fn day_side_shows_sky_on_the_dark_part() {
        let draw = DrawList {
            sky_linear: [0.16, 0.32, 0.75],
            sun: Some(sun_at(20.0)),
            ..with_discs(&[DiscInstance {
                night_linear: [0.0; 3],
                ..disc(POLE_UP, 1.0, [1.0, 0.0, 0.0])
            }])
        };
        for backend in BOTH_BACKENDS {
            for format in [
                wgpu::TextureFormat::Rgba8UnormSrgb,
                wgpu::TextureFormat::Rgba8Unorm,
            ] {
                let image =
                    render_offscreen_as(backend, format, [128, 128], 1.0, stars(&[]), &[], &draw)
                        .unwrap();
                let bare = DrawList {
                    discs: Vec::new(),
                    ..draw.clone()
                };
                let bare =
                    render_offscreen_as(backend, format, [128, 128], 1.0, stars(&[]), &[], &bare)
                        .unwrap();
                let [dark, sky] = [&image, &bare].map(|image| pixel(image, 128, 44, 64));
                assert!(
                    dark.iter().zip(sky).all(|(a, b)| a.abs_diff(b) <= 2),
                    "{backend:?} {format:?}: {dark:?} beside {sky:?}"
                );
            }
        }
    }

    #[test]
    fn disc_colour_is_the_same_on_srgb_and_linear_targets() {
        for backend in BOTH_BACKENDS {
            for format in [
                wgpu::TextureFormat::Rgba8UnormSrgb,
                wgpu::TextureFormat::Rgba8Unorm,
            ] {
                let draw = with_discs(&[full_disc()]);
                let image =
                    render_offscreen_as(backend, format, [128, 128], 1.0, stars(&[]), &[], &draw)
                        .unwrap();
                let red = pixel(&image, 128, 64, 64)[0];
                assert!((187..=190).contains(&red), "{backend:?} {format:?}: {red}");
            }
        }
    }

    #[test]
    fn later_disc_covers_the_earlier() {
        let dark = DiscInstance {
            lit_linear: [0.1; 3],
            ..full_disc()
        };
        for backend in BOTH_BACKENDS {
            let red = red_around(backend, &[], &with_discs(&[full_disc(), dark]))(0.0, 0.0);
            assert!(red < 100, "{backend:?}: {red}");
        }
    }

    #[test]
    fn body_points_show_over_discs() {
        let draw = DrawList {
            bodies: vec![point([0.0, 0.0, -1.0], 8.0)],
            ..with_discs(&[full_disc()])
        };
        for backend in BOTH_BACKENDS {
            assert_eq!(
                red_around(backend, &[], &draw)(0.0, 0.0),
                255,
                "{backend:?}"
            );
        }
    }

    #[test]
    fn ground_covers_a_setting_disc() {
        let draw = DrawList {
            ground_level: 0.0,
            camera: Camera {
                zenith_view: [0.0, 1.0, 0.0],
                ..IDENTITY
            },
            ..with_discs(&[full_disc()])
        };
        for backend in BOTH_BACKENDS {
            let red = red_around(backend, &[], &draw);
            assert!(red(0.0, 20.0) > 150, "{backend:?}");
            assert_eq!(red(0.0, -20.0), 0, "{backend:?}");
        }
    }

    #[test]
    fn faded_disc_lets_the_sky_through() {
        let faded = DiscInstance {
            alpha: 0.5,
            ..full_disc()
        };
        for backend in BOTH_BACKENDS {
            let red = red_around(backend, &[], &with_discs(&[faded]))(0.0, 0.0);
            assert!(red.abs_diff(137) <= 2, "{backend:?}: {red}");
        }
    }

    #[test]
    fn too_many_discs_are_rejected() {
        let draw = with_discs(&[full_disc(); MAX_DISCS + 1]);
        assert!(matches!(
            render_offscreen(Backend::Vulkan, 64, 64, 1.0, &[], &draw),
            Err(RenderError::InvalidArgument { .. })
        ));
    }

    const MAP_PX: [u32; 2] = [256, 128];
    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const BLACK: [u8; 4] = [0, 0, 0, 255];
    const LIT: u8 = 188;

    fn map_of(colour_at: impl Fn(f64, f64) -> [u8; 4]) -> Vec<u8> {
        let [width_px, height_px] = MAP_PX.map(f64::from);
        (0..MAP_PX[1])
            .flat_map(|y| (0..MAP_PX[0]).map(move |x| (f64::from(x), f64::from(y))))
            .flat_map(|(x, y)| {
                colour_at(
                    ((x + 0.5) / width_px - 0.5) * 360.0,
                    (0.5 - (y + 0.5) / height_px) * 180.0,
                )
            })
            .collect()
    }

    fn draw_mapped(
        backend: Backend,
        format: wgpu::TextureFormat,
        maps: &[(usize, &[u8])],
        disc: DiscInstance,
    ) -> Vec<u8> {
        let uploads: Vec<Upload<'_>> = maps
            .iter()
            .map(|&(slot, rgba)| Upload::Map(slot, MAP_PX, rgba))
            .collect();
        let draw = with_discs(&[disc]);
        render_offscreen_as(
            backend,
            format,
            [128, 128],
            1.0,
            stars(&[]),
            &uploads,
            &draw,
        )
        .unwrap()
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the tests stay inside the 128 px target"
    )]
    fn mapped(
        backend: Backend,
        maps: &[(usize, &[u8])],
        disc: DiscInstance,
    ) -> impl Fn(f32, f32) -> [u8; 3] + use<> {
        let image = draw_mapped(backend, wgpu::TextureFormat::Rgba8UnormSrgb, maps, disc);
        move |right_px, up_px| {
            let [red, green, blue, _] =
                pixel(&image, 128, (64.0 + right_px) as u32, (64.0 - up_px) as u32);
            [red, green, blue]
        }
    }

    fn assert_colour(actual: [u8; 3], expected: [u8; 3], context: &str) {
        assert!(
            actual.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 4),
            "{context}: {actual:?} is not {expected:?}"
        );
    }

    fn with_map(disc: DiscInstance) -> DiscInstance {
        DiscInstance {
            map: Some(3),
            ..disc
        }
    }

    #[test]
    fn map_is_the_right_way_round() {
        let map = map_of(|longitude_deg, latitude_deg| {
            if latitude_deg > 30.0 {
                [255; 4]
            } else if longitude_deg.abs() < 15.0 {
                RED
            } else if (30.0..60.0).contains(&longitude_deg) {
                GREEN
            } else if (-60.0..-30.0).contains(&longitude_deg) {
                BLUE
            } else {
                BLACK
            }
        });
        for backend in BOTH_BACKENDS {
            let colour = mapped(backend, &[(3, &map)], with_map(full_disc()));
            let context = format!("{backend:?}");
            assert_colour(colour(0.0, 0.0), [LIT, 0, 0], &context);
            assert_colour(colour(28.0, 0.0), [0, LIT, 0], &context);
            assert_colour(colour(-28.0, 0.0), [0, 0, LIT], &context);
            assert_colour(colour(0.0, 30.0), [LIT; 3], &context);
            assert_colour(colour(0.0, -30.0), [LIT, 0, 0], &context);
        }
    }

    #[test]
    fn every_part_of_a_large_map_is_uploaded() {
        const SIZE_PX: [u32; 2] = [2048, 1024];
        const ROWS: u32 = 64;
        let colours = [RED, GREEN, BLUE];
        let map: Vec<u8> = (0..SIZE_PX[1])
            .flat_map(|y| [colours[(y / ROWS % 3) as usize]; SIZE_PX[0] as usize])
            .flatten()
            .collect();
        for backend in BOTH_BACKENDS {
            for part in [2, 6, 10_u8] {
                let latitude_rad = std::f32::consts::PI * (0.5 - (f32::from(part) + 0.5) / 16.0);
                let disc = with_map(DiscInstance {
                    centre_px: [64.0, 64.0 + 1000.0 * latitude_rad.sin()],
                    right_px: [1000.0, 0.0],
                    up_px: [0.0, -1000.0],
                    shading: Shading::Glowing,
                    ..full_disc()
                });
                let uploads = [Upload::Map(3, SIZE_PX, &map)];
                let format = wgpu::TextureFormat::Rgba8UnormSrgb;
                let draw = with_discs(&[disc]);
                let image = render_offscreen_as(
                    backend,
                    format,
                    [128, 128],
                    1.0,
                    stars(&[]),
                    &uploads,
                    &draw,
                )
                .unwrap();
                let [red, green, blue, _] = pixel(&image, 128, 64, 64);
                let expected = colours[usize::from(part % 3)].map(|channel| channel.min(LIT));
                let context = format!("{backend:?} {part}");
                assert_colour(
                    [red, green, blue],
                    [expected[0], expected[1], expected[2]],
                    &context,
                );
            }
        }
    }

    #[test]
    fn turning_the_body_turns_the_map() {
        let map = map_of(|longitude_deg, _| {
            if (75.0..105.0).contains(&longitude_deg) {
                GREEN
            } else {
                BLACK
            }
        });
        let turned = [[-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]];
        for backend in BOTH_BACKENDS {
            let disc = with_map(disc(turned, 1.0, FROM_THE_VIEWER));
            let colour = mapped(backend, &[(3, &map)], disc);
            assert_colour(colour(0.0, 0.0), [0, LIT, 0], &format!("{backend:?}"));
            assert_colour(colour(20.0, 0.0), [0; 3], &format!("{backend:?}"));
        }
    }

    #[test]
    fn map_seam_leaves_no_line() {
        let map = map_of(|_, latitude_deg| {
            if latitude_deg.abs() < 10.0 {
                [255; 4]
            } else {
                BLACK
            }
        });
        let far_side = [[0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        for backend in BOTH_BACKENDS {
            let disc = with_map(disc(far_side, 1.0, FROM_THE_VIEWER));
            let colour = mapped(backend, &[(3, &map)], disc);
            for right in -30..30_i8 {
                let context = format!("{backend:?} {right}");
                assert_colour(colour(f32::from(right), 0.0), [LIT; 3], &context);
            }
        }
    }

    #[test]
    fn small_discs_use_smaller_mipmaps() {
        let checks: Vec<u8> = (0..MAP_PX[1])
            .flat_map(|y| (0..MAP_PX[0]).map(move |x| (x + y) % 2 == 0))
            .flat_map(|white| if white { [255; 4] } else { BLACK })
            .collect();
        for backend in BOTH_BACKENDS {
            let small = DiscInstance {
                right_px: [8.0, 0.0],
                up_px: [0.0, -8.0],
                lit_linear: WHITE,
                ..with_map(full_disc())
            };
            let colour = mapped(backend, &[(3, &checks)], small);
            for at in -5..5_i8 {
                for (right, up) in [(at, 0), (0, at)] {
                    let red = colour(f32::from(right), f32::from(up))[0];
                    assert!(red.abs_diff(128) <= 10, "{backend:?} {right} {up}: {red}");
                }
            }
        }
    }

    #[test]
    fn flattened_body_keeps_its_poles_at_the_edge() {
        let map = map_of(|_, latitude_deg| if latitude_deg > 60.0 { RED } else { BLUE });
        for backend in BOTH_BACKENDS {
            let disc = with_map(disc(POLE_UP, 0.9, FROM_THE_VIEWER));
            let colour = mapped(backend, &[(3, &map)], disc);
            assert_colour(colour(0.0, 34.0), [LIT, 0, 0], &format!("{backend:?}"));
            assert_colour(colour(0.0, 29.0), [0, 0, LIT], &format!("{backend:?}"));
        }
    }

    const RINGED_PX: f32 = 20.0;

    fn tilted(tilt_deg: f32) -> [[f32; 3]; 3] {
        let (sin, cos) = tilt_deg.to_radians().sin_cos();
        [[0.0, -sin, cos], [1.0, 0.0, 0.0], [0.0, cos, sin]]
    }

    fn with_ring(tilt_deg: f32, sun: [f32; 3]) -> DiscInstance {
        DiscInstance {
            right_px: [RINGED_PX, 0.0],
            up_px: [0.0, -RINGED_PX],
            map: Some(3),
            ring: Some(RingInstance {
                map: 9,
                inner: 1.2,
                outer: 2.2,
            }),
            ..disc(tilted(tilt_deg), 1.0, sun)
        }
    }

    fn ringed_colours(
        backend: Backend,
        disc: DiscInstance,
    ) -> impl Fn(f32, f32) -> [u8; 3] + use<> {
        let (planet, ring) = (map_of(|_, _| BLUE), map_of(|_, _| RED));
        let colour = mapped(backend, &[(3, &planet), (9, &ring)], disc);
        move |right, up| colour(right * RINGED_PX, up * RINGED_PX)
    }

    #[test]
    fn ring_passes_in_front_and_behind() {
        for backend in BOTH_BACKENDS {
            for (tilt_deg, front) in [(27.0, -1.0), (-27.0, 1.0)] {
                let colour = ringed_colours(backend, with_ring(tilt_deg, FROM_THE_VIEWER));
                let context = format!("{backend:?} {tilt_deg}");
                assert_colour(colour(0.0, 0.7 * front), [LIT, 0, 0], &context);
                assert_colour(colour(0.0, -0.7 * front), [0, 0, LIT], &context);
                assert_colour(colour(1.7, 0.0), [LIT, 0, 0], &context);
                assert_colour(colour(-1.7, 0.0), [LIT, 0, 0], &context);
                assert_colour(colour(1.1, 0.0), [0; 3], &context);
                assert_colour(colour(2.4, 0.0), [0; 3], &context);
                assert_colour(colour(0.0, -1.2), [0; 3], &context);
            }
        }
    }

    #[test]
    fn ring_map_runs_from_the_inner_to_the_outer_edge() {
        let ring = map_of(|longitude_deg, _| {
            if longitude_deg < 0.0 {
                RED
            } else {
                [0, 255, 0, 0]
            }
        });
        for backend in BOTH_BACKENDS {
            let colour = mapped(backend, &[(9, &ring)], with_ring(27.0, FROM_THE_VIEWER));
            for side in [-1.0, 1.0] {
                assert_colour(
                    colour(side * 28.0, 0.0),
                    [LIT, 0, 0],
                    &format!("{backend:?}"),
                );
                assert_colour(colour(side * 40.0, 0.0), [0; 3], &format!("{backend:?}"));
            }
        }
    }

    #[test]
    fn planet_shadow_falls_on_the_ring() {
        for backend in BOTH_BACKENDS {
            let colour = ringed_colours(backend, with_ring(27.0, [-0.98, 0.0, 0.2]));
            assert!(
                colour(1.7, 0.0)[0] < 40,
                "{backend:?}: {:?}",
                colour(1.7, 0.0)
            );
            assert_colour(colour(-1.7, 0.0), [LIT, 0, 0], &format!("{backend:?}"));
        }
    }

    #[test]
    fn ring_shadow_falls_on_the_planet() {
        let (sin, cos) = 20.0_f32.to_radians().sin_cos();
        for backend in BOTH_BACKENDS {
            let ringed = with_ring(10.0, [0.0, sin, cos]);
            let bare = DiscInstance {
                ring: None,
                ..ringed
            };
            let [shaded, lit] =
                [ringed, bare].map(|disc| ringed_colours(backend, disc)(0.0, -0.5)[2]);
            assert!(shaded < 40 && lit > 150, "{backend:?}: {shaded} {lit}");
        }
    }

    #[test]
    fn a_squeezed_ring_shadow_is_even() {
        let planet = map_of(|_, _| BLUE);
        let striped = map_of(|longitude_deg, _| {
            if (longitude_deg + 180.0) % 45.0 < 22.5 {
                RED
            } else {
                [255, 0, 0, 0]
            }
        });
        let (sin, cos) = 8.0_f32.to_radians().sin_cos();
        for backend in BOTH_BACKENDS {
            let maps = [(3, planet.as_slice()), (9, striped.as_slice())];
            let colour = mapped(backend, &maps, with_ring(3.0, [0.0, sin, cos]));
            for up in [-3.0, -4.0] {
                for right in -8..8_i8 {
                    let blue = colour(f32::from(right), up)[2];
                    assert!(blue.abs_diff(137) <= 8, "{backend:?} {right} {up}: {blue}");
                }
            }
        }
    }

    #[test]
    fn ring_is_dimmer_from_its_dark_side() {
        for backend in BOTH_BACKENDS {
            let colour = ringed_colours(backend, with_ring(5.0, [0.0, -0.5, 0.866]));
            let red = colour(1.7, 0.0)[0];
            assert!((95..125).contains(&red), "{backend:?}: {red}");
        }
    }

    #[test]
    fn edge_on_ring_vanishes_smoothly() {
        let (planet, ring) = (map_of(|_, _| BLUE), map_of(|_, _| RED));
        let maps = [(3, planet.as_slice()), (9, ring.as_slice())];
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        for backend in BOTH_BACKENDS {
            for tilt_deg in [0.0, 0.002] {
                let edge_on = with_ring(tilt_deg, FROM_THE_VIEWER);
                let bare = DiscInstance {
                    ring: None,
                    ..edge_on
                };
                let [ringed, bare] =
                    [edge_on, bare].map(|disc| draw_mapped(backend, format, &maps, disc));
                let worst = ringed.iter().zip(&bare).map(|(a, b)| a.abs_diff(*b)).max();
                assert!(worst <= Some(4), "{backend:?} {tilt_deg}: {worst:?}");
            }
            let colour = mapped(backend, &maps, with_ring(0.5, [0.0, 0.1, 0.995]));
            for right in 28..42_i8 {
                let brightest = (-3..=3_i8)
                    .map(|up| colour(f32::from(right), f32::from(up))[0])
                    .max()
                    .unwrap();
                assert!(brightest > 40, "{backend:?} {right}: {brightest}");
            }
        }
    }

    #[test]
    fn missing_maps_draw_the_plain_disc() {
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        for backend in BOTH_BACKENDS {
            let waiting = with_ring(27.0, FROM_THE_VIEWER);
            let plain = DiscInstance {
                map: None,
                ring: None,
                ..waiting
            };
            assert!(
                draw_mapped(backend, format, &[], waiting)
                    == draw_mapped(backend, format, &[], plain),
                "{backend:?}"
            );
        }
    }

    #[test]
    fn mapped_colour_is_the_same_on_srgb_and_linear_targets() {
        let (planet, ring) = (map_of(|_, _| [90, 120, 200, 255]), map_of(|_, _| RED));
        let maps = [(3, planet.as_slice()), (9, ring.as_slice())];
        for backend in BOTH_BACKENDS {
            let disc = with_ring(27.0, FROM_THE_VIEWER);
            let [srgb, linear] = [
                wgpu::TextureFormat::Rgba8UnormSrgb,
                wgpu::TextureFormat::Rgba8Unorm,
            ]
            .map(|format| draw_mapped(backend, format, &maps, disc));
            for (x, y) in [(64, 64), (64, 78), (98, 64)] {
                let (srgb, linear) = (pixel(&srgb, 128, x, y), pixel(&linear, 128, x, y));
                assert!(
                    srgb.iter().zip(linear).all(|(a, b)| a.abs_diff(b) <= 2),
                    "{backend:?} {x} {y}: {srgb:?} {linear:?}"
                );
            }
        }
    }

    fn direction(ra_deg: f32, dec_deg: f32) -> [f32; 3] {
        let (sin_ra, cos_ra) = ra_deg.to_radians().sin_cos();
        let (sin_dec, cos_dec) = dec_deg.to_radians().sin_cos();
        [cos_dec * cos_ra, cos_dec * sin_ra, sin_dec]
    }

    fn glowing(ra_deg: f32, dec_deg: f32) -> DrawList {
        let (sin_ra, cos_ra) = ra_deg.to_radians().sin_cos();
        let (sin_dec, cos_dec) = dec_deg.to_radians().sin_cos();
        let camera = Camera {
            view_from_icrs: [
                [sin_ra, -cos_ra, 0.0],
                [-sin_dec * cos_ra, -sin_dec * sin_ra, cos_dec],
                direction(ra_deg, dec_deg).map(|axis| -axis),
            ],
            fov_rad: std::f32::consts::FRAC_PI_2,
            zenith_view: [0.0, 1.0, 0.0],
        };
        DrawList {
            milky_way_alpha: 1.0,
            atmosphere: 0.0,
            ground_level: -1.0,
            ..list(camera, &[])
        }
    }

    fn draw_glow(
        backend: Backend,
        format: wgpu::TextureFormat,
        map: &[u8],
        points: &[PointInstance],
        draw: &DrawList,
    ) -> Vec<u8> {
        let uploads = [Upload::Map(MILKY_WAY_MAP, MAP_PX, map)];
        render_offscreen_as(
            backend,
            format,
            [128, 128],
            1.0,
            stars(points),
            &uploads,
            draw,
        )
        .unwrap()
    }

    fn glow(backend: Backend, map: &[u8], draw: &DrawList) -> Vec<u8> {
        draw_glow(backend, wgpu::TextureFormat::Rgba8UnormSrgb, map, &[], draw)
    }

    fn centre_of_light(image: &[u8]) -> [f32; 2] {
        let mut sums = [0.0_f32; 3];
        for (index, texel) in (0_u16..).zip(image.as_chunks::<4>().0) {
            let red = f32::from(texel[0]);
            sums[0] += red * f32::from(index % 128);
            sums[1] += red * f32::from(index / 128);
            sums[2] += red;
        }
        assert!(sums[2] > 0.0, "nothing was drawn");
        [sums[0] / sums[2], sums[1] / sums[2]]
    }

    #[test]
    fn the_glow_lines_up_with_the_stars() {
        for (ra_deg, dec_deg) in [(90.0, 30.0), (200.0, -50.0), (330.0, 78.0), (181.0, 5.0)] {
            let spot = direction(ra_deg, dec_deg);
            let map = map_of(|longitude_deg, latitude_deg| {
                let (sin_dec, cos_dec) = latitude_deg.to_radians().sin_cos();
                let (sin_ra, cos_ra) = longitude_deg.to_radians().sin_cos();
                let cosine: f64 = [cos_dec * cos_ra, cos_dec * sin_ra, sin_dec]
                    .into_iter()
                    .zip(spot)
                    .map(|(a, b)| a * f64::from(b))
                    .sum();
                if cosine > 5.0_f64.to_radians().cos() {
                    [255; 4]
                } else {
                    BLACK
                }
            });
            let draw = glowing(ra_deg + 14.0, dec_deg - 9.0);
            let star = DrawList {
                bodies: vec![point(spot, 6.0)],
                ..draw.clone()
            };
            for backend in BOTH_BACKENDS {
                let [x, y] = centre_of_light(&glow(backend, &map, &draw));
                let star = render_offscreen(backend, 128, 128, 1.0, &[], &star).unwrap();
                let [star_x, star_y] = centre_of_light(&star);
                assert!(
                    (x - star_x).hypot(y - star_y) <= 1.0,
                    "{backend:?} {ra_deg} {dec_deg}: {x} {y}, star {star_x} {star_y}"
                );
            }
        }
    }

    #[test]
    fn the_glow_is_dimmer_near_the_horizon() {
        let map = map_of(|_, _| [128, 128, 128, 255]);
        let clear = glowing(40.0, 0.0);
        let hazy = DrawList {
            atmosphere: 1.0,
            ..clear.clone()
        };
        for backend in BOTH_BACKENDS {
            let (clear, hazy) = (glow(backend, &map, &clear), glow(backend, &map, &hazy));
            for (y, expected) in [(2, 122), (59, 27)] {
                assert!(
                    pixel(&clear, 128, 64, y)[0].abs_diff(128) <= 1,
                    "{backend:?} {y}"
                );
                let red = pixel(&hazy, 128, 64, y)[0];
                assert!(red.abs_diff(expected) <= 2, "{backend:?} {y}: {red}");
            }
        }
    }

    #[test]
    fn the_glow_adds_to_the_sky_behind_the_stars_and_the_ground() {
        let map = map_of(|_, _| BLUE);
        let draw = DrawList {
            ground_level: 0.0,
            sky_linear: [0.0, 0.2, 0.0],
            bodies: vec![point(direction(40.0, 20.0), 8.0)],
            ..glowing(40.0, 0.0)
        };
        for backend in BOTH_BACKENDS {
            let image = glow(backend, &map, &draw);
            let [red, green, blue, _] = pixel(&image, 128, 20, 30);
            assert_colour([red, green, blue], [0, 124, 255], &format!("{backend:?}"));
            assert_eq!(pixel(&image, 128, 64, 90), BLACK, "{backend:?}");
            assert_eq!(centre_of_light(&image)[0].round(), 64.0, "{backend:?}");
        }
    }

    #[test]
    fn an_invisible_milky_way_is_not_drawn() {
        let map = map_of(|_, _| [255; 4]);
        let draw = glowing(0.0, 0.0);
        let hidden = DrawList {
            milky_way_alpha: 0.0,
            ..draw.clone()
        };
        for backend in BOTH_BACKENDS {
            assert!(is_black(&glow(backend, &map, &hidden)), "{backend:?}");
            let missing = render_offscreen(backend, 64, 64, 1.0, &[], &draw).unwrap();
            assert!(is_black(&missing), "{backend:?}");
        }
    }

    #[test]
    fn milky_way_colour_is_the_same_on_srgb_and_linear_targets() {
        let map = map_of(|_, _| [200, 150, 90, 255]);
        let draw = DrawList {
            milky_way_alpha: 0.16,
            ..glowing(0.0, 0.0)
        };
        for backend in BOTH_BACKENDS {
            for format in [
                wgpu::TextureFormat::Rgba8UnormSrgb,
                wgpu::TextureFormat::Rgba8Unorm,
            ] {
                let image = draw_glow(backend, format, &map, &[], &draw);
                let [red, green, blue, _] = pixel(&image, 128, 64, 64);
                assert_colour(
                    [red, green, blue],
                    [86, 62, 34],
                    &format!("{backend:?} {format:?}"),
                );
            }
        }
    }

    #[test]
    fn uniforms_carry_milky_way_alpha() {
        let draw = DrawList {
            milky_way_alpha: 0.16,
            ..drifting()
        };
        let values = view::uniform_values(200, 100, 2.0, &draw);
        assert!((values[23] - 0.16).abs() < f32::EPSILON, "{values:?}");
    }

    #[test]
    fn night_leaves_only_red() {
        let ahead = [0.0, 0.0, -1.0];
        let map = map_of(|_, _| [90, 150, 200, 255]);
        let day = DrawList {
            sky_linear: [0.16, 0.32, 0.75],
            ground_linear: [0.10, 0.09, 0.07],
            ..list(
                Camera {
                    zenith_view: [0.0, 1.0, 0.0],
                    ..IDENTITY
                },
                &[],
            )
        };
        let star = [PointInstance {
            color_linear: [0.4, 0.6, 1.0],
            ..point(ahead, 8.0)
        }];
        let lines = [line([-0.5, 0.0, -0.866], [0.5, 0.0, -0.866])];
        let label_upload = [Upload::Label(LABEL_RECT, &[255; 64])];
        let glow_upload = [Upload::Map(MILKY_WAY_MAP, MAP_PX, &map)];
        let galaxy = [ellipse(0.0, 0.0, [10.0, 5.0], 30.0)];
        let cluster = [symbol(DeepSkyShape::GlobularCluster, 1.0)];
        let glass = DrawList {
            lenses: vec![
                lens(LensKind::Bar, [8.0, 8.0, 48.0, 48.0]),
                lens(LensKind::Panel, [8.0, 64.0, 112.0, 60.0]),
                lens(LensKind::Ring, [64.0, 8.0, 48.0, 48.0]),
            ],
            ..day.clone()
        };
        let parts: [(&str, Geometry<'_>, &[Upload<'_>], DrawList); 9] = [
            ("sky and ground", stars(&[]), &[], day),
            ("glass", stars(&[]), &[], glass),
            ("star", stars(&star), &[], list(IDENTITY, &[])),
            (
                "line",
                Geometry {
                    points: &[],
                    lines: &lines,
                    deep_sky: &[],
                },
                &[],
                lined(90.0),
            ),
            (
                "label",
                stars(&[]),
                &label_upload,
                labelled(label(ahead, 1.0)),
            ),
            ("disc", stars(&[]), &[], with_discs(&[full_disc()])),
            ("Milky Way", stars(&[]), &glow_upload, glowing(0.0, 0.0)),
            ("glow", objects(&galaxy), &[], deep(0.0, 0.0, 1)),
            ("cluster symbol", objects(&cluster), &[], deep(0.0, 0.0, 1)),
        ];
        for backend in BOTH_BACKENDS {
            for format in [
                wgpu::TextureFormat::Rgba8UnormSrgb,
                wgpu::TextureFormat::Rgba8Unorm,
            ] {
                for (name, geometry, uploads, draw) in &parts {
                    let draw = DrawList {
                        night: 1.0,
                        ..draw.clone()
                    };
                    let image = render_offscreen_as(
                        backend,
                        format,
                        [128, 128],
                        1.0,
                        *geometry,
                        uploads,
                        &draw,
                    )
                    .unwrap();
                    let pixels = image.as_chunks::<4>().0;
                    assert!(
                        pixels.iter().all(|p| p[1..3] == [0; 2]),
                        "{backend:?} {format:?}: the {name} is not red"
                    );
                    assert!(
                        pixels.iter().any(|p| p[0] > 50),
                        "{backend:?} {format:?}: the {name} is missing"
                    );
                }
            }
        }
    }

    fn along(ra_deg: f32, dec_deg: f32, angle_deg: f32) -> [f32; 3] {
        let (sin_ra, cos_ra) = ra_deg.to_radians().sin_cos();
        let (sin_dec, cos_dec) = dec_deg.to_radians().sin_cos();
        let (sin_angle, cos_angle) = angle_deg.to_radians().sin_cos();
        let north = [-sin_dec * cos_ra, -sin_dec * sin_ra, cos_dec];
        let east = [-sin_ra, cos_ra, 0.0];
        [0, 1, 2].map(|axis| north[axis] * cos_angle + east[axis] * sin_angle)
    }

    fn ellipse(
        ra_deg: f32,
        dec_deg: f32,
        [length_deg, width_deg]: [f32; 2],
        angle_deg: f32,
    ) -> DeepSkyInstance {
        let half = |size_deg: f32| (size_deg / 2.0).to_radians();
        DeepSkyInstance {
            direction: direction(ra_deg, dec_deg),
            major: along(ra_deg, dec_deg, angle_deg).map(|axis| axis * half(length_deg)),
            minor: along(ra_deg, dec_deg, angle_deg + 90.0).map(|axis| axis * half(width_deg)),
            color_linear: WHITE,
            display_mag: 5.0,
            shape: DeepSkyShape::Glow,
        }
    }

    fn symbol(shape: DeepSkyShape, size_deg: f32) -> DeepSkyInstance {
        DeepSkyInstance {
            shape,
            ..ellipse(0.0, 0.0, [size_deg; 2], 0.0)
        }
    }

    fn objects(deep_sky: &[DeepSkyInstance]) -> Geometry<'_> {
        Geometry {
            points: &[],
            lines: &[],
            deep_sky,
        }
    }

    #[test]
    fn quick_frames_only_leave_out_deep_sky_objects() {
        const SIZE_PX: [u32; 2] = [128, 128];
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let glow = [ellipse(0.0, 0.0, [20.0; 2], 0.0)];
        let beside = DiscInstance {
            centre_px: [-500.0, 64.0],
            ..full_disc()
        };
        let on_screen = DiscInstance {
            centre_px: [128.0, 128.0],
            ..full_disc()
        };
        let draw = DrawList {
            discs: vec![beside, on_screen],
            bodies: vec![point([0.5, 0.0, -1.0], 2.0), point([0.0, 0.5, -1.0], 40.0)],
            ..deep(0.0, 0.0, 1)
        };
        for backend in BOTH_BACKENDS {
            let frames = |quick_frames: u8, draw: &DrawList| -> Vec<Vec<u8>> {
                let (gpu, _) = open_gpu(backend, &|_| Ok(None)).unwrap();
                let (device, queue) = (&gpu.device, &gpu.queue);
                let mut pipelines =
                    Pipelines::new(device, queue, format, SIZE_PX, objects(&glow)).unwrap();
                pipelines.quick_frames = quick_frames;
                let mut frame = || {
                    pipelines.write(device, queue, 1.0, draw).unwrap();
                    read_frame(&gpu, &pipelines, format, SIZE_PX, 1.0, draw)
                };
                vec![frame(), frame(), frame()]
            };
            let whole = frames(0, &draw);
            let without_glow = frames(
                0,
                &DrawList {
                    deep_sky_count: 0,
                    ..draw.clone()
                },
            );
            assert!(whole[0] != without_glow[0], "{backend:?}: no glow");
            let quick = frames(QUICK_FRAMES, &draw);
            assert!(quick[0] == without_glow[0], "{backend:?}: the first frame");
            assert!(quick[1..] == whole[1..], "{backend:?}: the later frames");
        }
    }

    fn deep(ra_deg: f32, dec_deg: f32, count: u32) -> DrawList {
        DrawList {
            milky_way_alpha: 0.0,
            deep_sky_count: count,
            ..glowing(ra_deg, dec_deg)
        }
    }

    fn with_fov(draw: DrawList, fov_deg: f32) -> DrawList {
        DrawList {
            camera: Camera {
                fov_rad: fov_deg.to_radians(),
                zenith_view: [0.0, 0.0, -1.0],
                ..draw.camera
            },
            ..draw
        }
    }

    fn draw_deep(
        backend: Backend,
        pixels_per_dp: f32,
        deep_sky: &[DeepSkyInstance],
        draw: &DrawList,
    ) -> Vec<u8> {
        render_offscreen_as(
            backend,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            [128, 128],
            pixels_per_dp,
            objects(deep_sky),
            &[],
            draw,
        )
        .unwrap()
    }

    fn lit(image: &[u8]) -> Vec<[f32; 2]> {
        (0_u16..)
            .zip(image.as_chunks::<4>().0)
            .filter(|(_, texel)| texel[0] > 0)
            .map(|(index, _)| [f32::from(index % 128) - 63.5, f32::from(index / 128) - 63.5])
            .collect()
    }

    #[test]
    fn a_new_version_replaces_the_galaxies() {
        let galaxy = |version, galaxies: &[DeepSkyInstance]| DrawList {
            galaxies: galaxies.iter().map(DeepSkyInstance::packed).collect(),
            galaxy_version: version,
            ..deep(0.0, 0.0, 0)
        };
        let round = [ellipse(0.0, 0.0, [8.0, 8.0], 0.0)];
        for backend in BOTH_BACKENDS {
            let (gpu, _) = open_gpu(backend, &|_| Ok(None)).unwrap();
            let format = wgpu::TextureFormat::Rgba8UnormSrgb;
            let mut pipelines =
                Pipelines::new(&gpu.device, &gpu.queue, format, [128, 128], objects(&[])).unwrap();
            let mut is_lit = |draw: &DrawList| {
                pipelines.write(&gpu.device, &gpu.queue, 1.0, draw).unwrap();
                let image = read_frame(&gpu, &pipelines, format, [128, 128], 1.0, draw);
                !lit(&image).is_empty()
            };
            assert!(is_lit(&galaxy(1, &round)), "{backend:?}");
            assert!(is_lit(&galaxy(1, &[])), "{backend:?}");
            assert!(!is_lit(&galaxy(2, &[])), "{backend:?}");
            assert!(is_lit(&galaxy(3, &round)), "{backend:?}");
            let hidden = DrawList {
                deep_sky_alpha: 0.0,
                ..galaxy(3, &round)
            };
            assert!(!is_lit(&hidden), "{backend:?}");
        }
    }

    fn farthest_px(image: &[u8]) -> f32 {
        lit(image)
            .into_iter()
            .map(|[x, y]| x.hypot(y))
            .fold(0.0, f32::max)
    }

    fn brightest(image: &[u8]) -> u8 {
        image.as_chunks::<4>().0.iter().map(|p| p[0]).max().unwrap()
    }

    #[test]
    fn an_early_renderer_draws_the_same_sky() {
        let star = [point(direction(0.0, 0.0), 6.0)];
        let line = [line(direction(-5.0, 0.0), direction(5.0, 0.0))];
        let glow = [ellipse(0.0, 0.0, [10.0, 5.0], 0.0)];
        let only_line = Geometry {
            lines: &line,
            ..Geometry::default()
        };
        for backend in [Backend::Auto, Backend::Vulkan] {
            for (geometry, format) in [
                (stars(&star), LIKELY_FORMAT),
                (only_line, LIKELY_FORMAT),
                (objects(&glow), LIKELY_FORMAT),
                (stars(&star), wgpu::TextureFormat::Rgba8Unorm),
                (stars(&star), wgpu::TextureFormat::Bgra8UnormSrgb),
            ] {
                let draw = DrawList {
                    line_alpha: 1.0,
                    deep_sky_count: u32::try_from(geometry.deep_sky.len()).unwrap(),
                    ..deep(0.0, 0.0, 0)
                };
                let EarlyRenderer { gpu, pipelines } = EarlyRenderer::open(backend).unwrap();
                let mut pipelines =
                    Pipelines::fitted(Some(pipelines), &gpu, format, geometry).unwrap();
                pipelines.glass.resize(&gpu.device, [64, 64]);
                pipelines
                    .write(&gpu.device, &gpu.queue, 1.0, &draw)
                    .unwrap();
                let early = read_frame(&gpu, &pipelines, format, [64, 64], 1.0, &draw);
                let usual = render_offscreen_as(
                    Backend::Vulkan,
                    format,
                    [64, 64],
                    1.0,
                    geometry,
                    &[],
                    &draw,
                )
                .unwrap();
                assert!(!is_black(&usual), "{backend:?} {geometry:?} {format:?}");
                assert_eq!(early, usual, "{backend:?} {geometry:?} {format:?}");
            }
        }
    }

    #[test]
    fn gles_is_never_opened_early() {
        assert!(matches!(
            EarlyRenderer::open(Backend::Gles),
            Err(RenderError::NoGpu {
                backend: Backend::Gles
            })
        ));
    }

    #[test]
    fn the_long_axis_points_the_right_way() {
        let galaxy = [ellipse(10.0, 40.0, [20.0, 4.0], 35.0)];
        let rolled = {
            let draw = deep(10.0, 40.0, 1);
            let [x, y, z] = draw.camera.view_from_icrs;
            DrawList {
                camera: Camera {
                    view_from_icrs: [y, x.map(|axis| -axis), z],
                    ..draw.camera
                },
                ..draw
            }
        };
        for draw in [deep(10.0, 40.0, 1), deep(35.0, 25.0, 1), rolled] {
            for backend in BOTH_BACKENDS {
                let image = draw_deep(backend, 1.0, &galaxy, &draw);
                for (angle_deg, is_lit) in
                    [(35.0, true), (215.0, true), (125.0, false), (305.0, false)]
                {
                    let (sin, cos) = 8.0_f32.to_radians().sin_cos();
                    let (centre, away) = (direction(10.0, 40.0), along(10.0, 40.0, angle_deg));
                    let spot = [0, 1, 2].map(|axis| centre[axis] * cos + away[axis] * sin);
                    let star = DrawList {
                        deep_sky_count: 0,
                        bodies: vec![point(spot, 3.0)],
                        ..draw.clone()
                    };
                    let star = render_offscreen(backend, 128, 128, 1.0, &[], &star).unwrap();
                    let [x, y] = centre_of_light(&star).map(f32::round);
                    assert_eq!(red_px(&image, x, y) > 40, is_lit, "{backend:?} {angle_deg}");
                }
            }
        }
    }

    #[test]
    fn glows_have_their_true_size() {
        let draw = with_fov(deep(0.0, 0.0, 1), 60.0);
        for backend in BOTH_BACKENDS {
            let image = draw_deep(backend, 1.0, &[ellipse(0.0, 0.0, [10.0; 2], 0.0)], &draw);
            let radius_px = farthest_px(&image);
            assert!((radius_px - 10.4).abs() <= 2.0, "{backend:?}: {radius_px}");
        }
    }

    #[test]
    fn small_objects_keep_a_smallest_size() {
        let tiny = [ellipse(0.0, 0.0, [0.02 / 60.0; 2], 0.0)];
        for backend in BOTH_BACKENDS {
            let radius_px = farthest_px(&draw_deep(backend, 2.0, &tiny, &deep(0.0, 0.0, 1)));
            assert!((3.0..=6.0).contains(&radius_px), "{backend:?}: {radius_px}");
        }
    }

    #[test]
    fn packed_objects_carry_every_value() {
        let words = |object: &DeepSkyInstance| {
            let bytes = object.packed();
            [0, 1, 2, 3, 4, 5].map(|at| {
                let start = 4 * at;
                u32::from_ne_bytes([0, 1, 2, 3].map(|byte| bytes[start + byte]))
            })
        };
        let object = DeepSkyInstance {
            color_linear: [1.0, 0.25, 0.0],
            display_mag: 12.345,
            shape: DeepSkyShape::GlobularCluster,
            ..ellipse(40.0, -30.0, [2.0, 1.0], 60.0)
        };
        let [x, y, z, color, sizes, turn_and_mag] = words(&object);
        assert_eq!([x, y, z].map(f32::from_bits), object.direction);
        assert_eq!(color, 1023 | 512 << 10 | 2 << 30);
        let long_deg = f32::from_bits(((sizes & 0x7_ffff) << 9) + (97 << 23)).to_degrees();
        assert!((long_deg - 1.0).abs() < 4e-5, "{long_deg}");
        assert_eq!(sizes >> 19, 1024);
        assert_eq!(turn_and_mag >> 16, 12_345);
        for (angle_deg, expected_deg) in [
            (0.0, 0.0),
            (60.0, 60.0),
            (90.0, 90.0),
            (150.0, -30.0),
            (200.0, 20.0),
        ] {
            let [.., tall, _] = words(&ellipse(40.0, -30.0, [1.0, 2.0], angle_deg));
            assert_eq!(tall, sizes, "{angle_deg}");
            for (ra_deg, dec_deg) in [(40.0, -30.0), (200.0, 89.9)] {
                let turned = ellipse(ra_deg, dec_deg, [2.0, 1.0], angle_deg);
                let [.., turn_and_mag] = words(&turned);
                let half_tan = (turn_and_mag & 0xffff) as u16;
                let turn_deg = 2.0
                    * (f64::from(half_tan.cast_signed()) / 32767.0)
                        .atan()
                        .to_degrees();
                let away_deg = (turn_deg - expected_deg).rem_euclid(180.0);
                assert!(
                    away_deg.min(180.0 - away_deg) < 0.01,
                    "{angle_deg} at {dec_deg}: {turn_deg}"
                );
            }
        }
    }

    #[test]
    fn objects_fade_in_over_a_magnitude() {
        let faint = [DeepSkyInstance {
            color_linear: [0.5; 3],
            display_mag: 8.0,
            ..ellipse(0.0, 0.0, [20.0; 2], 0.0)
        }];
        for (limit_mag, alpha, expected) in [
            (7.9, 1.0, 0),
            (8.5, 1.0, 137),
            (9.0, 1.0, 188),
            (12.0, 0.5, 137),
        ] {
            let draw = DrawList {
                deep_sky_limit_mag: limit_mag,
                deep_sky_alpha: alpha,
                ..deep(0.0, 0.0, 1)
            };
            for backend in BOTH_BACKENDS {
                let red = brightest(&draw_deep(backend, 1.0, &faint, &draw));
                assert!(
                    red.abs_diff(expected) <= 2,
                    "{backend:?} {limit_mag} {alpha}: {red}"
                );
            }
        }
    }

    #[test]
    fn only_the_first_ones_are_drawn() {
        let pair = [
            ellipse(15.0, 0.0, [5.0; 2], 0.0),
            ellipse(345.0, 0.0, [5.0; 2], 0.0),
        ];
        for backend in BOTH_BACKENDS {
            let image = draw_deep(backend, 1.0, &pair, &deep(0.0, 0.0, 1));
            assert!(
                !lit(&image).is_empty() && lit(&image).iter().all(|[x, _]| *x < 0.0),
                "{backend:?}"
            );
            assert!(is_black(&draw_deep(
                backend,
                1.0,
                &pair,
                &deep(0.0, 0.0, 0)
            )));
        }
    }

    #[test]
    fn an_open_cluster_is_a_ring_of_dots() {
        for backend in BOTH_BACKENDS {
            for (shape, share_lit, centre_lit) in [
                (DeepSkyShape::GlobularCluster, 1.0..=1.0, true),
                (DeepSkyShape::OpenCluster, 0.1..=0.35, false),
            ] {
                let draw = with_fov(deep(0.0, 0.0, 1), 10.0);
                let image = draw_deep(backend, 4.0, &[symbol(shape, 0.1)], &draw);
                let at = |angle_deg: f32, radius_px: f32| {
                    let (sin, cos) = angle_deg.to_radians().sin_cos();
                    red_px(&image, 64.0 + radius_px * cos, 64.0 + radius_px * sin) > 100
                };
                let around = (0_u16..360).filter(|&step| at(f32::from(step), 28.0));
                let share = around.count() as f32 / 360.0;
                assert!(share_lit.contains(&share), "{backend:?} {shape:?}: {share}");
                assert_eq!(at(0.0, 0.0), centre_lit, "{backend:?} {shape:?}");
                assert!(!at(45.0, 14.0), "{backend:?} {shape:?} is filled");
            }
        }
    }

    #[test]
    fn dots_hold_still_while_zooming() {
        let cluster = [symbol(DeepSkyShape::OpenCluster, 2.0)];
        for backend in BOTH_BACKENDS {
            let dots = |radius_px: f32| {
                let draw = with_fov(deep(0.0, 0.0, 1), 128.0 / radius_px);
                let image = draw_deep(backend, 4.0, &cluster, &draw);
                (0_u16..360)
                    .map(|step| {
                        let (sin, cos) = f32::from(step).to_radians().sin_cos();
                        red_px(&image, 64.0 + radius_px * cos, 64.0 + radius_px * sin) > 100
                    })
                    .collect::<Vec<_>>()
            };
            let (before, after) = (dots(44.0), dots(50.0));
            let moved = before.iter().zip(&after).filter(|(a, b)| a != b).count();
            assert!(before.contains(&true), "{backend:?}");
            assert!(moved <= 36, "{backend:?}: {moved} of 360 changed");
        }
    }

    #[test]
    fn a_symbol_grows_with_its_cluster() {
        let cluster = [symbol(DeepSkyShape::GlobularCluster, 2.0)];
        let draw = with_fov(deep(0.0, 0.0, 1), 4.0);
        for backend in BOTH_BACKENDS {
            let radius_px = farthest_px(&draw_deep(backend, 1.0, &cluster, &draw));
            assert!((radius_px - 32.0).abs() <= 2.0, "{backend:?}: {radius_px}");
        }
    }

    #[test]
    fn a_huge_object_survives_the_edge() {
        let draw = with_fov(deep(0.0, 0.0, 1), 180.0);
        for backend in BOTH_BACKENDS {
            let cloud = [ellipse(80.0, 0.0, [11.0; 2], 0.0)];
            let image = draw_deep(backend, 1.0, &cloud, &draw);
            let spots = lit(&image);
            assert!(!spots.is_empty(), "{backend:?}");
            for [x, y] in spots {
                let [x, y] = [x / 64.0, y / 64.0];
                let r2 = x * x + y * y;
                let ahead = (1.0 - r2) / (1.0 + r2);
                let east = -2.0 * x / (1.0 + r2);
                let (sin, cos) = 80.0_f32.to_radians().sin_cos();
                let away_deg = (ahead * cos + east * sin).acos().to_degrees();
                assert!(away_deg <= 5.5 + 1.8, "{backend:?} {x} {y}: {away_deg}");
            }
            let behind = [ellipse(174.0, 0.0, [11.0; 2], 0.0)];
            assert!(is_black(&draw_deep(backend, 1.0, &behind, &draw)));
        }
    }

    #[test]
    fn the_ground_covers_deep_sky() {
        let sunk = [ellipse(0.0, -20.0, [10.0; 2], 0.0)];
        let draw = DrawList {
            ground_level: 0.0,
            ..deep(0.0, 0.0, 1)
        };
        for backend in BOTH_BACKENDS {
            assert!(
                is_black(&draw_deep(backend, 1.0, &sunk, &draw)),
                "{backend:?}"
            );
        }
    }

    #[test]
    fn deep_sky_is_dimmer_near_the_horizon() {
        let low = [DeepSkyInstance {
            color_linear: [0.5; 3],
            ..ellipse(0.0, 5.0, [3.0, 20.0], 0.0)
        }];
        let clear = deep(0.0, 0.0, 1);
        let hazy = DrawList {
            atmosphere: 1.0,
            ..clear.clone()
        };
        for backend in BOTH_BACKENDS {
            let [clear, hazy] =
                [&clear, &hazy].map(|draw| brightest(&draw_deep(backend, 1.0, &low, draw)));
            assert!(clear.abs_diff(186) <= 4, "{backend:?}: {clear}");
            assert!(hazy.abs_diff(68) <= 8, "{backend:?}: {hazy}");
        }
    }

    #[test]
    fn stars_show_through_a_glow() {
        let quarter = [DeepSkyInstance {
            color_linear: [0.25; 3],
            ..ellipse(0.0, 0.0, [20.0; 2], 0.0)
        }];
        let draw = DrawList {
            bodies: vec![PointInstance {
                color_linear: [0.25; 3],
                ..point(direction(0.0, 0.0), 8.0)
            }],
            ..deep(0.0, 0.0, 1)
        };
        for backend in BOTH_BACKENDS {
            let red = brightest(&draw_deep(backend, 1.0, &quarter, &draw));
            assert!(red.abs_diff(188) <= 2, "{backend:?}: {red}");
        }
    }

    #[test]
    fn too_many_deep_sky_objects_are_refused() {
        let result = render_offscreen(Backend::Vulkan, 64, 64, 1.0, &[], &deep(0.0, 0.0, 1));
        assert!(matches!(result, Err(RenderError::InvalidArgument { .. })));
    }

    #[test]
    fn uniforms_carry_the_deep_sky_values() {
        let draw = DrawList {
            deep_sky_alpha: 0.25,
            deep_sky_limit_mag: 8.5,
            ..drifting()
        };
        let values = view::uniform_values(200, 100, 2.0, &draw);
        assert!(
            (values[32] - 0.25).abs() + (values[33] - 8.5).abs() < f32::EPSILON,
            "{values:?}"
        );
    }

    #[test]
    fn bad_map_sizes_are_rejected() {
        for (slot, size_px, length) in [
            (0, [0, 4], 0),
            (0, [4, 0], 0),
            (0, [4, 4], 63),
            (0, [2049, 1], 2049 * 4),
            (0, [1, 2049], 2049 * 4),
            (0, [u32::MAX, u32::MAX], 4),
            (MAX_MAPS, [4, 4], 64),
        ] {
            assert!(
                matches!(
                    discs::check_map(2048, slot, size_px, length),
                    Err(RenderError::InvalidArgument { .. })
                ),
                "{slot} {size_px:?} {length}"
            );
        }
        assert!(discs::check_map(2048, MAX_MAPS - 1, [2048, 1024], 2048 * 1024 * 4).is_ok());
    }

    #[test]
    fn resizing_keeps_the_picture() {
        let star = [point([0.0, 0.0, -1.0], 8.0)];
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let (portrait, landscape) = ([100, 200], [200, 100]);
        for backend in BOTH_BACKENDS {
            let (gpu, _) = open_gpu(backend, &|_| Ok(None)).unwrap();
            let mut pipelines =
                Pipelines::new(&gpu.device, &gpu.queue, format, portrait, stars(&star)).unwrap();
            let draw = DrawList {
                sky_linear: [0.1; 3],
                lenses: vec![lens(LensKind::Panel, [20.0, 80.0, 60.0, 60.0])],
                ..list(IDENTITY, &[])
            };
            pipelines
                .write(&gpu.device, &gpu.queue, 1.0, &draw)
                .unwrap();
            let first = read_frame(&gpu, &pipelines, format, portrait, 1.0, &draw);
            pipelines.glass.resize(&gpu.device, landscape);
            pipelines
                .write(&gpu.device, &gpu.queue, 1.0, &draw)
                .unwrap();
            let turned = read_frame(&gpu, &pipelines, format, landscape, 1.0, &draw);
            let mut fresh =
                Pipelines::new(&gpu.device, &gpu.queue, format, landscape, stars(&star)).unwrap();
            fresh.write(&gpu.device, &gpu.queue, 1.0, &draw).unwrap();
            let expected = read_frame(&gpu, &fresh, format, landscape, 1.0, &draw);
            assert!(turned == expected, "{backend:?}");
            pipelines.glass.resize(&gpu.device, portrait);
            pipelines
                .write(&gpu.device, &gpu.queue, 1.0, &draw)
                .unwrap();
            let last = read_frame(&gpu, &pipelines, format, portrait, 1.0, &draw);
            assert!(first == last, "{backend:?}");
        }
    }

    fn lens(kind: LensKind, rect_px: [f32; 4]) -> LensInstance {
        LensInstance {
            rect_px,
            radius_px: rect_px[2].min(rect_px[3]) / 2.0,
            edge_dp: 4.0,
            alpha: 1.0,
            kind,
        }
    }

    fn horizon() -> DrawList {
        DrawList {
            sky_linear: [1.0; 3],
            ..list(
                Camera {
                    zenith_view: [0.0, 1.0, 0.0],
                    ..IDENTITY
                },
                &[],
            )
        }
    }

    fn through(
        backend: Backend,
        pixels_per_dp: f32,
        lens: LensInstance,
        draw: DrawList,
    ) -> Vec<u8> {
        let draw = DrawList {
            lenses: vec![lens],
            ..draw
        };
        render_offscreen(backend, 256, 256, pixels_per_dp, &[], &draw).unwrap()
    }

    #[test]
    fn a_clear_lens_changes_nothing() {
        for backend in BOTH_BACKENDS {
            let bare = render_offscreen(backend, 256, 256, 2.0, &[], &horizon()).unwrap();
            let clear = LensInstance {
                alpha: 0.0,
                ..lens(LensKind::Panel, [40.0, 40.0, 160.0, 160.0])
            };
            assert!(
                bare == through(backend, 2.0, clear, horizon()),
                "{backend:?}"
            );
        }
    }

    #[test]
    fn the_middle_of_a_lens_does_not_bend() {
        for backend in BOTH_BACKENDS {
            let bare = render_offscreen(backend, 256, 256, 2.0, &[], &horizon()).unwrap();
            let ring = lens(LensKind::Ring, [88.0, 88.0, 80.0, 80.0]);
            let bent = through(backend, 2.0, ring, horizon());
            for y in 124..132 {
                assert_eq!(
                    pixel(&bare, 256, 128, y),
                    pixel(&bent, 256, 128, y),
                    "{backend:?}"
                );
            }
            assert!(bare != bent, "{backend:?}");
        }
    }

    #[test]
    fn the_edge_bends_as_snell_says() {
        for backend in BOTH_BACKENDS {
            for (below_horizon_px, red_lit, blue_lit) in
                [(20, true, true), (23, false, true), (26, false, false)]
            {
                let y = 128 + below_horizon_px;
                let bottom_px = y as f32 + 0.5 + 16.0;
                let bar = LensInstance {
                    radius_px: 96.0,
                    edge_dp: 16.0,
                    ..lens(LensKind::Bar, [8.0, bottom_px - 200.0, 240.0, 200.0])
                };
                let [red, _, blue, _] = pixel(&through(backend, 4.0, bar, horizon()), 256, 128, y);
                assert_eq!(
                    (red > 131, blue > 131),
                    (red_lit, blue_lit),
                    "{backend:?} {below_horizon_px} px: {red} {blue}"
                );
            }
        }
    }

    #[test]
    fn a_panel_blurs_more_than_a_bar_and_a_ring_not_at_all() {
        for backend in BOTH_BACKENDS {
            let below_horizon = |kind| {
                let lens = lens(kind, [40.0, 40.0, 176.0, 176.0]);
                pixel(&through(backend, 2.4, lens, horizon()), 256, 128, 131)[0]
            };
            let [ring, bar, panel] =
                [LensKind::Ring, LensKind::Bar, LensKind::Panel].map(below_horizon);
            assert_eq!(ring, 0, "{backend:?}");
            assert!(panel > bar + 10, "{backend:?}: {bar} {panel}");
        }
    }

    #[test]
    fn shade_darkens_glass_and_zero_adds_nothing() {
        let grey = DrawList {
            sky_linear: [0.2; 3],
            ground_level: -1.0,
            ..list(IDENTITY, &[])
        };
        let encoded = 1.055 * 0.2_f32.powf(1.0 / 2.4) - 0.055;
        for backend in BOTH_BACKENDS {
            for (glass_shade, expected) in [
                (0.0, encoded + 0.028),
                (0.5, (encoded + 0.055) / 2.0 + 0.028),
            ] {
                let draw = DrawList {
                    glass_shade,
                    ..grey.clone()
                };
                let panel = lens(LensKind::Panel, [40.0, 40.0, 176.0, 176.0]);
                let red = pixel(&through(backend, 1.0, panel, draw), 256, 128, 128)[0];
                assert!(
                    (f32::from(red) - expected * 255.0).abs() < 2.5,
                    "{backend:?} {glass_shade}: {red}"
                );
            }
        }
    }

    #[test]
    fn solid_glass_hides_the_sky() {
        for backend in BOTH_BACKENDS {
            let draw = DrawList {
                glass_solid: true,
                ..horizon()
            };
            let panel = lens(LensKind::Panel, [40.0, 40.0, 176.0, 176.0]);
            let image = through(backend, 1.0, panel, draw);
            for y in [100, 156] {
                let [red, green, blue, _] = pixel(&image, 256, 128, y);
                assert!(
                    red.abs_diff(22) + green.abs_diff(21) + blue.abs_diff(20) <= 2,
                    "{backend:?}: {red} {green} {blue}"
                );
            }
        }
    }

    fn day_sky() -> DrawList {
        DrawList {
            sky_linear: [0.16, 0.32, 0.75],
            ..horizon()
        }
    }

    #[test]
    fn glass_casts_no_shadow() {
        for backend in BOTH_BACKENDS {
            let bare = render_offscreen(backend, 256, 256, 1.0, &[], &day_sky()).unwrap();
            for kind in [LensKind::Bar, LensKind::Panel] {
                let image = through(
                    backend,
                    1.0,
                    lens(kind, [78.0, 28.0, 100.0, 60.0]),
                    day_sky(),
                );
                for (x, y) in [
                    (128, 26),
                    (128, 90),
                    (76, 58),
                    (180, 58),
                    (80, 30),
                    (128, 110),
                ] {
                    assert_eq!(
                        pixel(&image, 256, x, y),
                        pixel(&bare, 256, x, y),
                        "{backend:?} {kind:?} at {x}, {y}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_lens_partly_off_screen_is_drawn() {
        for backend in BOTH_BACKENDS {
            for rect_px in [
                [-88.0, -88.0, 176.0, 176.0],
                [168.0, 168.0, 176.0, 176.0],
                [300.0, 300.0, 40.0, 40.0],
            ] {
                let image = through(backend, 1.0, lens(LensKind::Panel, rect_px), day_sky());
                let bare = render_offscreen(backend, 256, 256, 1.0, &[], &day_sky()).unwrap();
                let on_screen = rect_px[0] < 256.0;
                assert_eq!(image != bare, on_screen, "{backend:?} {rect_px:?}");
            }
        }
    }

    #[test]
    fn glass_shows_the_same_sky_when_only_its_rows_are_kept() {
        let bodies: Vec<PointInstance> = (0..200)
            .map(|index| {
                let (angle, away) = (index as f32 * 2.4, (index as f32 / 200.0).sqrt() * 1.9);
                let [x, y] = [angle.cos() * away.sin(), angle.sin() * away.sin()];
                point([x, y, -away.cos()], 1.0 + (index % 5) as f32)
            })
            .collect();
        let bar = |rect_px| lens(LensKind::Bar, rect_px);
        let panel = |rect_px| lens(LensKind::Panel, rect_px);
        let ring = lens(LensKind::Ring, [100.0, 500.0, 90.0, 90.0]);
        let layouts = [
            vec![
                bar([10.0, 30.0, 280.0, 60.0]),
                bar([10.0, 1120.0, 280.0, 70.0]),
            ],
            vec![ring, panel([0.0, 800.0, 300.0, 460.0])],
            vec![
                panel([10.0, 200.0, 280.0, 300.0]),
                panel([20.0, 700.5, 200.0, 90.0]),
            ],
            vec![bar([10.0, -30.0, 280.0, 60.0])],
        ];
        for (backend, height_px) in BOTH_BACKENDS
            .into_iter()
            .flat_map(|backend| [1200, 1172, 1203].map(|height_px| (backend, height_px)))
        {
            for (lenses, pixels_per_dp) in layouts.iter().zip([2.625, 2.625, 3.5, 4.0]) {
                let draw = DrawList {
                    lenses: lenses.clone(),
                    line_alpha: 1.0,
                    figure: Some(0),
                    ground_linear: [0.10, 0.09, 0.07],
                    ..list(
                        Camera {
                            fov_rad: 1.2,
                            zenith_view: [0.0, 0.8, -0.6],
                            ..IDENTITY
                        },
                        &bodies,
                    )
                };
                let side = line([-0.2, -0.95, -0.24], [0.3, 0.95, -0.1]);
                let geometry = Geometry {
                    points: &[],
                    lines: &[side],
                    deep_sky: &[],
                };
                let [direct, copied] = [0.0, f32::MIN_POSITIVE].map(|night| {
                    render_offscreen_as(
                        backend,
                        wgpu::TextureFormat::Rgba8UnormSrgb,
                        [300, height_px],
                        pixels_per_dp,
                        geometry,
                        &[],
                        &DrawList {
                            night,
                            ..draw.clone()
                        },
                    )
                    .unwrap()
                });
                let apart = direct.iter().zip(&copied).map(|(a, b)| a.abs_diff(*b));
                assert!(apart.max() <= Some(1), "{backend:?} {height_px} {lenses:?}");
            }
        }
    }

    #[test]
    fn too_many_lenses_are_refused() {
        let draw = DrawList {
            lenses: vec![lens(LensKind::Bar, [0.0, 0.0, 9.0, 9.0]); MAX_LENSES + 1],
            ..list(IDENTITY, &[])
        };
        let result = render_offscreen(Backend::Vulkan, 64, 64, 1.0, &[], &draw);
        assert!(matches!(result, Err(RenderError::InvalidArgument { .. })));
    }
}
