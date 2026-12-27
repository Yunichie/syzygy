use crate::caps::{Caps, Placed, Window, place_on_curve};
use crate::frame::{FrameInstances, count_up_to};
use crate::records::{self, PADDING_BYTES, RECORD_BYTES};
use crate::{
    ADDED, MAX_BODIES, PackedPoint, Pipeline, PointInstance, RenderError, create_pipeline_of,
};

const FASTEST_RAD_PER_YEAR: f32 = 5.1e-5;
const MOST: f32 = i16::MAX as f32;
const MILLIMAG: f32 = 1000.0;
const CHUNK: u32 = 128;
const WIDEST_GAP: u32 = 1;

pub(crate) const MOST_BYTES: usize = MAX_BODIES * RECORD_BYTES;

impl PointInstance {
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "every value is clamped to the range of its bits"
    )]
    pub fn packed(&self) -> PackedPoint {
        let [x, y, z] = self.direction.map(f32::to_bits);
        let [r, g, b] = self
            .color_linear
            .map(|part| (part.clamp(0.0, 1.0) * 1023.0).round() as u32);
        let color = r | g << 10 | b << 20 | u32::from(self.moves) << 30;
        let half = |value: f32| u32::from((value.round() as i16).cast_unsigned());
        let [east, north, up] = self
            .motion_rad_per_year
            .map(|part| half((part / FASTEST_RAD_PER_YEAR * MOST).clamp(-MOST, MOST)));
        let mag = half((self.v_mag * MILLIMAG).clamp(-MOST, MOST));
        records::from_words([x, y, z, color, east | north << 16, up | mag << 16])
    }
}

const UNSEEN_MARGIN_MAG: f32 = 0.01;

pub(crate) fn pack_bodies(
    bodies: &[PointInstance],
) -> Result<(u32, impl Iterator<Item = PackedPoint>), RenderError> {
    let count = count_up_to(MAX_BODIES, "bodies", bodies.len())?;
    Ok((count, bodies.iter().map(PointInstance::packed)))
}

pub(crate) struct PointsPipeline {
    pipeline: Pipeline,
    stars: Points,
    faint: Points,
    faint_version: u32,
    frame: wgpu::Buffer,
    first_body_byte: u64,
    body_count: u32,
}

struct Points {
    buffer: wgpu::Buffer,
    caps: Caps,
}

impl Points {
    fn new(device: &wgpu::Device, points: &[PointInstance]) -> Result<Self, RenderError> {
        let mut ordered: Vec<_> = points.iter().map(PointInstance::packed).collect();
        ordered.sort_by_cached_key(|point| place_on_curve(placed(point).direction));
        Self::from_packed(device, &ordered)
    }

    fn from_packed(device: &wgpu::Device, points: &[PackedPoint]) -> Result<Self, RenderError> {
        Ok(Self {
            buffer: records::buffer(device, "points", points)?,
            caps: Caps::new(count(points.len())?, CHUNK, points.iter().map(placed)),
        })
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "each half is read by itself"
)]
pub(crate) fn placed(point: &PackedPoint) -> Placed {
    let mut words = [0; RECORD_BYTES / 4];
    for (word, chunk) in words.iter_mut().zip(point.as_chunks().0) {
        *word = u32::from_ne_bytes(*chunk);
    }
    let [x, y, z, _, east_north, up_mag] = words;
    let half = |word: u32| f32::from((word as u16).cast_signed());
    let motion = [half(east_north), half(east_north >> 16), half(up_mag)];
    Placed {
        direction: [x, y, z].map(f32::from_bits),
        reach_rad: 0.0,
        motion_rad_per_year: motion.map(|part| part / MOST * FASTEST_RAD_PER_YEAR),
        mag: half(up_mag >> 16) / MILLIMAG,
    }
}

fn count(points: usize) -> Result<u32, RenderError> {
    u32::try_from(points).map_err(|_| RenderError::InvalidArgument {
        reason: format!("too many points: {points}"),
    })
}

impl PointsPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        view_layout: &wgpu::BindGroupLayout,
        points: &[PointInstance],
        frame: &wgpu::Buffer,
    ) -> Result<Self, RenderError> {
        let stars = Points::new(device, points)?;
        let pipeline = create_pipeline_of(
            wgpu::PrimitiveTopology::TriangleList,
            device,
            "points",
            &[Some(view_layout)],
            shader!("view", "records"; "points"),
            &records::slots(),
            wgpu::ColorTargetState {
                format,
                blend: Some(ADDED),
                write_mask: wgpu::ColorWrites::ALL,
            },
        );
        Ok(Self {
            pipeline,
            stars,
            faint: Points::from_packed(device, &[])?,
            faint_version: 0,
            frame: frame.clone(),
            first_body_byte: 0,
            body_count: 0,
        })
    }

    pub(crate) fn set_stars(
        &mut self,
        device: &wgpu::Device,
        stars: &[PointInstance],
    ) -> Result<(), RenderError> {
        self.stars = Points::new(device, stars)?;
        Ok(())
    }

    pub(crate) fn write_bodies(
        &mut self,
        frame: &mut FrameInstances,
        bodies: &[PointInstance],
        only_above: Option<f32>,
    ) -> Result<(), RenderError> {
        let (count, packed) = pack_bodies(bodies)?;
        self.first_body_byte = frame.push(packed);
        let may_be_seen = |limit_mag: f32| {
            let mut bodies = bodies.iter();
            bodies.any(|body| body.v_mag < limit_mag + UNSEEN_MARGIN_MAG)
        };
        self.body_count = if only_above.is_none_or(may_be_seen) {
            count
        } else {
            0
        };
        Ok(())
    }

    pub(crate) fn write_faint(
        &mut self,
        device: &wgpu::Device,
        points: &[PackedPoint],
        version: u32,
    ) -> Result<(), RenderError> {
        if self.faint_version != version {
            self.faint = Points::from_packed(device, points)?;
            self.faint_version = version;
        }
        Ok(())
    }

    pub(crate) fn draw_stars(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        view: &wgpu::BindGroup,
        window: &Window,
        limit_mag: f32,
    ) {
        self.draw_seen(pass, view, &self.stars, window, limit_mag);
    }

    pub(crate) fn draw_faint(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        view: &wgpu::BindGroup,
        window: &Window,
        limit_mag: f32,
    ) {
        self.draw_seen(pass, view, &self.faint, window, limit_mag);
    }

    fn draw_seen(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        view: &wgpu::BindGroup,
        points: &Points,
        window: &Window,
        limit_mag: f32,
    ) {
        let seen = points.caps.seen(window, limit_mag, WIDEST_GAP);
        let first_byte = PADDING_BYTES as u64;
        records::draw(pass, &self.pipeline, view, &points.buffer, first_byte, seen);
    }

    pub(crate) fn draw_bodies(&self, pass: &mut wgpu::RenderPass<'_>, view: &wgpu::BindGroup) {
        let all = Some(0..self.body_count);
        records::draw(
            pass,
            &self.pipeline,
            view,
            &self.frame,
            self.first_body_byte,
            all,
        );
    }
}
