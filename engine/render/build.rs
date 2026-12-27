use std::error::Error;
use std::path::Path;
use std::{env, fs};

use naga::ShaderStage;
use naga::back::pipeline_constants::process_overrides;
use naga::back::spv;
use naga::proc::{BoundsCheckPolicies, BoundsCheckPolicy};
use naga::valid::{Capabilities, ValidationFlags, Validator};

const SHADERS: [&[&str]; 12] = [
    &["view", "arcs"],
    &["view", "records", "deep_sky"],
    &["view", "discs"],
    &["view", "ground"],
    &["view", "labels"],
    &["view", "lines"],
    &["view", "milky_way"],
    &["view", "records", "points"],
    &["view", "sky"],
    &["glass", "copy"],
    &["glass", "lens"],
    &["glass", "soften"],
];

fn main() -> Result<(), Box<dyn Error>> {
    let out = env::var("OUT_DIR")?;
    let options = spv::Options {
        lang_version: (1, 0),
        flags: spv::WriterFlags::empty(),
        bounds_check_policies: BoundsCheckPolicies {
            index: BoundsCheckPolicy::Restrict,
            buffer: BoundsCheckPolicy::Restrict,
            image_load: BoundsCheckPolicy::Restrict,
            binding_array: BoundsCheckPolicy::Unchecked,
        },
        ..spv::Options::default()
    };
    for parts in SHADERS {
        let name = parts.last().ok_or("a shader without a file")?;
        let mut source = String::new();
        for part in parts {
            let path = format!("src/{part}.wgsl");
            println!("cargo::rerun-if-changed={path}");
            source.push_str(&fs::read_to_string(path)?);
        }
        let module = naga::front::wgsl::parse_str(&source)
            .map_err(|error| format!("{name}: {}", error.emit_to_string(&source)))?;
        let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .map_err(|error| format!("{name}: {}", error.emit_to_string(&source)))?;
        for (stage, entry_point) in [
            (ShaderStage::Vertex, "vertex_main"),
            (ShaderStage::Fragment, "fragment_main"),
        ] {
            let constants = Default::default();
            let (module, info) =
                process_overrides(&module, &info, Some((stage, entry_point)), &constants)?;
            let pipeline = spv::PipelineOptions {
                shader_stage: stage,
                entry_point: entry_point.to_owned(),
            };
            let words = spv::write_vec(&module, &info, &options, Some(&pipeline))?;
            let bytes: Vec<u8> = words.into_iter().flat_map(u32::to_ne_bytes).collect();
            fs::write(
                Path::new(&out).join(format!("{name}.{entry_point}.spv")),
                bytes,
            )?;
        }
    }
    Ok(())
}
