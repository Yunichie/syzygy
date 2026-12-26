use crate::records::{self, PADDING_BYTES};
use crate::{ADDED, DeepSkyInstance, DeepSkyShape, PackedObject, RenderError, create_pipeline_of};

const MOST: f32 = i16::MAX as f32;
const MILLIMAG: f32 = 1000.0;
const RATIO_STEPS: f32 = 2047.0;
const IS_HALF: u32 = 1 << 30;
const IS_SECOND_HALF: u32 = 1 << 31;
const LARGEST_WHOLE_RAD: f32 = 5e-4;

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn short_float(value: f32) -> u32 {
    const SMALLEST: u32 = 97 << 23;
    const ROUNDING: u32 = 1 << 8;
    const LARGEST: u32 = 0x7_ffff;
    ((value.to_bits() + ROUNDING).saturating_sub(SMALLEST) >> 9).min(LARGEST)
}

impl DeepSkyInstance {
    #[must_use]
    pub fn packed(&self) -> PackedObject {
        records::from_words(self.words())
    }

    fn halves(&self) -> [PackedObject; 2] {
        let [x, y, z, color, sizes, turn_and_mag] = self.words();
        [IS_HALF, IS_HALF | IS_SECOND_HALF]
            .map(|half| records::from_words([x, y, z, color, sizes | half, turn_and_mag]))
    }

    fn needs_halves(&self) -> bool {
        self.shape != DeepSkyShape::Glow || dot(self.major, self.major).sqrt() > LARGEST_WHOLE_RAD
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "every value is clamped to the range of its bits"
    )]
    fn words(&self) -> [u32; 6] {
        let [x, y, z] = self.direction;
        let across = x.hypot(y);
        let east = if across > 0.0 {
            [-y / across, x / across, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let north = [-z * east[1], z * east[0], x * east[1] - y * east[0]];
        let sized = |axis: [f32; 3]| (dot(axis, axis).sqrt().max(f32::MIN_POSITIVE), axis);
        let [mut long, mut short] = [self.major, self.minor].map(sized);
        if short.0 > long.0 * (1.0 + 0.5 / RATIO_STEPS) {
            (long, short) = (short, long);
        }
        let [cos, sin] = [north, east].map(|axis| dot(long.1, axis) / long.0);
        let ratio = (short.0 / long.0 * RATIO_STEPS).round().min(RATIO_STEPS) as u32;
        let half_tan = sin * cos.signum() / (1.0 + cos.abs());
        let half = |value: f32| u32::from((value.round() as i16).cast_unsigned());
        let [r, g, b] = self
            .color_linear
            .map(|part| (part.clamp(0.0, 1.0).sqrt() * 1023.0).round() as u32);
        let shape = match self.shape {
            DeepSkyShape::Glow => 0,
            DeepSkyShape::OpenCluster => 1,
            DeepSkyShape::GlobularCluster => 2,
        };
        let mag = half((self.display_mag * MILLIMAG).clamp(-MOST, MOST));
        [
            x.to_bits(),
            y.to_bits(),
            z.to_bits(),
            r | g << 10 | b << 20 | shape << 30,
            short_float(long.0) | ratio << 19,
            half(half_tan * MOST) | mag << 16,
        ]
    }
}

pub(crate) struct DeepSkyPipeline {
    pipeline: wgpu::RenderPipeline,
    objects: Objects,
    galaxies: Objects,
    galaxy_version: u32,
}

struct Objects {
    buffer: wgpu::Buffer,
    count: u32,
    halved: Vec<u32>,
}

impl Objects {
    fn new(device: &wgpu::Device, objects: &[DeepSkyInstance]) -> Result<Self, RenderError> {
        let mut packed = Vec::new();
        let mut halved = Vec::new();
        for (index, object) in (0..).zip(objects) {
            if object.needs_halves() {
                packed.extend(object.halves());
                halved.push(index);
            } else {
                packed.push(object.packed());
            }
        }
        Ok(Self {
            buffer: records::buffer(device, "deep sky", &packed)?,
            count: count(objects.len())?,
            halved,
        })
    }

    fn from_packed(device: &wgpu::Device, objects: &[PackedObject]) -> Result<Self, RenderError> {
        Ok(Self {
            buffer: records::buffer(device, "deep sky", objects)?,
            count: count(objects.len())?,
            halved: Vec::new(),
        })
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "the objects are counted in 32 bits"
    )]
    fn draw_first(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        pipeline: &wgpu::RenderPipeline,
        view: &wgpu::BindGroup,
        count: u32,
    ) {
        let halved = self.halved.partition_point(|&index| index < count) as u32;
        let records = 0..count + halved;
        records::draw(
            pass,
            pipeline,
            view,
            &self.buffer,
            PADDING_BYTES as u64,
            Some(records),
        );
    }
}

fn count(objects: usize) -> Result<u32, RenderError> {
    u32::try_from(objects).map_err(|_| RenderError::InvalidArgument {
        reason: format!("too many deep-sky objects: {objects}"),
    })
}

impl DeepSkyPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        view_layout: &wgpu::BindGroupLayout,
        objects: &[DeepSkyInstance],
    ) -> Result<Self, RenderError> {
        let pipeline = create_pipeline_of(
            wgpu::PrimitiveTopology::TriangleList,
            device,
            "deep sky",
            &[Some(view_layout)],
            concat!(
                include_str!("view.wgsl"),
                include_str!("records.wgsl"),
                include_str!("deep_sky.wgsl")
            ),
            &records::slots(),
            wgpu::ColorTargetState {
                format,
                blend: Some(ADDED),
                write_mask: wgpu::ColorWrites::ALL,
            },
        );
        Ok(Self {
            pipeline,
            objects: Objects::new(device, objects)?,
            galaxies: Objects::from_packed(device, &[])?,
            galaxy_version: 0,
        })
    }

    pub(crate) fn set_objects(
        &mut self,
        device: &wgpu::Device,
        objects: &[DeepSkyInstance],
    ) -> Result<(), RenderError> {
        self.objects = Objects::new(device, objects)?;
        Ok(())
    }

    pub(crate) fn write_galaxies(
        &mut self,
        device: &wgpu::Device,
        galaxies: &[PackedObject],
        version: u32,
    ) -> Result<(), RenderError> {
        if self.galaxy_version != version {
            self.galaxies = Objects::from_packed(device, galaxies)?;
            self.galaxy_version = version;
        }
        Ok(())
    }

    pub(crate) fn check(&self, count: u32) -> Result<(), RenderError> {
        if count > self.objects.count {
            return Err(RenderError::InvalidArgument {
                reason: format!(
                    "{count} deep-sky objects to draw, only {} uploaded",
                    self.objects.count
                ),
            });
        }
        Ok(())
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, view: &wgpu::BindGroup, count: u32) {
        self.objects.draw_first(pass, &self.pipeline, view, count);
    }

    pub(crate) fn draw_galaxies(&self, pass: &mut wgpu::RenderPass<'_>, view: &wgpu::BindGroup) {
        self.galaxies
            .draw_first(pass, &self.pipeline, view, self.galaxies.count);
    }
}
