use std::borrow::Cow;

pub const VERTEX_MAIN: &str = "vertex_main";
pub const FRAGMENT_MAIN: &str = "fragment_main";

#[derive(Clone, Copy)]
pub struct Shader {
    pub wgsl: &'static str,
    pub vertex_spirv: &'static [u8],
    pub fragment_spirv: &'static [u8],
}

macro_rules! shader {
    ($($part:literal),+; $name:literal) => {
        crate::shader::Shader {
            wgsl: concat!(
                $(include_str!(concat!($part, ".wgsl")),)+
                include_str!(concat!($name, ".wgsl"))
            ),
            vertex_spirv: include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".vertex_main.spv")),
            fragment_spirv: include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".fragment_main.spv")),
        }
    };
}

impl Shader {
    pub fn modules(self, device: &wgpu::Device, label: &str) -> [wgpu::ShaderModule; 2] {
        if are_ready_made(device) {
            return [
                (VERTEX_MAIN, self.vertex_spirv),
                (FRAGMENT_MAIN, self.fragment_spirv),
            ]
            .map(|(entry_point, spirv)| {
                let entry_points = [wgpu::PassthroughShaderEntryPoint {
                    name: entry_point.into(),
                    workgroup_size: (0, 0, 0),
                }];
                let descriptor = wgpu::ShaderModuleDescriptorPassthrough {
                    label: Some(label),
                    entry_points: entry_points.as_slice().into(),
                    spirv: Some(wgpu::util::make_spirv_raw(spirv)),
                    ..wgpu::ShaderModuleDescriptorPassthrough::default()
                };
                // SAFETY: the build script makes this SPIR-V from the checked WGSL with the
                // compiler and the bounds checks that wgpu uses itself.
                unsafe { device.create_shader_module_passthrough(descriptor) }
            });
        }
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: compact_source(self.wgsl),
        });
        [module.clone(), module]
    }
}

fn compact_source(wgsl: &'static str) -> wgpu::ShaderSource<'static> {
    let Ok(mut module) = wgpu::naga::front::wgsl::parse_str(wgsl) else {
        return wgpu::ShaderSource::Wgsl(wgsl.into());
    };
    wgpu::naga::compact::compact(&mut module, wgpu::naga::compact::KeepUnused::No);
    wgpu::ShaderSource::Naga(Cow::Owned(module.clone()))
}

pub fn are_ready_made(device: &wgpu::Device) -> bool {
    let features = device.features();
    features.contains(wgpu::Features::PASSTHROUGH_SHADERS)
}

pub fn ready_made(adapter: &wgpu::Adapter) -> wgpu::Features {
    if adapter.get_info().backend == wgpu::Backend::Vulkan {
        adapter.features() & wgpu::Features::PASSTHROUGH_SHADERS
    } else {
        wgpu::Features::empty()
    }
}
