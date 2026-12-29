use wgpu::util::DeviceExt;

use crate::caps::{Caps, Placed, Window, place_on_curve};
use crate::{LineInstance, Pipeline, RenderError, create_pipeline, write_f32s};

const INSTANCE_BYTES: usize = 52;
const VERTICES: u32 = 34;
const CHUNK: u32 = 8;
const WIDEST_GAP: u32 = 2;

fn instance_bytes(line: &LineInstance) -> [u8; INSTANCE_BYTES] {
    let mut bytes = [0; INSTANCE_BYTES];
    write_f32s(
        &mut bytes,
        [
            line.from,
            line.from_motion_rad_per_year,
            line.to,
            line.to_motion_rad_per_year,
        ]
        .into_iter()
        .flatten()
        .chain([line.constellation as f32]),
    );
    bytes
}

pub(crate) struct LinesPipeline {
    pipeline: Pipeline,
    instances: wgpu::Buffer,
    caps: Caps,
}

fn placed(line: &LineInstance) -> Placed {
    let length = |v: [f32; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let sum = [0, 1, 2].map(|axis| line.from[axis] + line.to[axis]);
    let apart = [0, 1, 2].map(|axis| line.from[axis] - line.to[axis]);
    let double = length(sum);
    let [from, to] = [line.from_motion_rad_per_year, line.to_motion_rad_per_year];
    Placed {
        direction: sum.map(|part| part / double.max(f32::MIN_POSITIVE)),
        reach_rad: length(apart).atan2(double),
        motion_rad_per_year: if length(from) > length(to) { from } else { to },
        mag: 0.0,
    }
}

fn upload(
    device: &wgpu::Device,
    lines: &[LineInstance],
) -> Result<(wgpu::Buffer, Caps), RenderError> {
    let count = u32::try_from(lines.len()).map_err(|_| RenderError::InvalidArgument {
        reason: format!("too many lines: {}", lines.len()),
    })?;
    let mut lines = lines.to_vec();
    lines.sort_by_cached_key(|line| place_on_curve(placed(line).direction));
    let bytes: Vec<u8> = lines.iter().flat_map(instance_bytes).collect();
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("lines"),
        contents: &bytes,
        usage: wgpu::BufferUsages::VERTEX,
    });
    Ok((buffer, Caps::new(count, CHUNK, lines.iter().map(placed))))
}

impl LinesPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        view_layout: &wgpu::BindGroupLayout,
        lines: &[LineInstance],
    ) -> Result<Self, RenderError> {
        let (instances, caps) = upload(device, lines)?;
        let pipeline = create_pipeline(
            device,
            "lines",
            &[Some(view_layout)],
            shader!("view"; "lines"),
            &[Some(wgpu::VertexBufferLayout {
                array_stride: INSTANCE_BYTES as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &const {
                    wgpu::vertex_attr_array![
                        0 => Float32x3,
                        1 => Float32x3,
                        2 => Float32x3,
                        3 => Float32x3,
                        4 => Float32,
                    ]
                },
            })],
            wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            },
        );
        Ok(Self {
            pipeline,
            instances,
            caps,
        })
    }

    pub(crate) fn set_lines(
        &mut self,
        device: &wgpu::Device,
        lines: &[LineInstance],
    ) -> Result<(), RenderError> {
        (self.instances, self.caps) = upload(device, lines)?;
        Ok(())
    }

    pub(crate) fn look(&mut self, screen: &Window) {
        self.caps.look(screen, f32::INFINITY);
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, window: &Window) {
        let mut seen = self.caps.seen(window, f32::INFINITY, WIDEST_GAP).peekable();
        if seen.peek().is_none() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, self.instances.slice(..));
        for range in seen {
            pass.draw(0..VERTICES, range);
        }
    }
}
