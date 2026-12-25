//! Every shader is valid and translates for Vulkan and Metal under the rules of `wgpu`.

use naga::back::{msl, spv};
use naga::valid::{Capabilities, ModuleInfo, ValidationFlags, Validator};
use naga::{Module, ShaderStage};
use ohmic_gpu::shader::{
    ELIMINATION_ENTRY, PROBE_ENTRY, Precision, Route, elimination_source, probe_source,
};

use crate::strict_metal::strict_source;

fn validate(source: &str, capabilities: Capabilities) -> Result<(Module, ModuleInfo), String> {
    let module = naga::front::wgsl::parse_str(source).map_err(|e| e.emit_to_string(source))?;
    let info = Validator::new(ValidationFlags::all(), capabilities)
        .validate(&module)
        .map_err(|e| e.emit_to_string(source))?;
    Ok((module, info))
}

fn to_spirv(source: &str, entry: &str, capabilities: Capabilities) -> Vec<u32> {
    let (module, info) = validate(source, capabilities).unwrap();
    let options = spv::Options { lang_version: (1, 3), ..Default::default() };
    let pipeline =
        spv::PipelineOptions { shader_stage: ShaderStage::Compute, entry_point: entry.to_owned() };
    spv::write_vec(&module, &info, &options, Some(&pipeline)).unwrap()
}

fn to_msl(source: &str, entry: &str) -> String {
    let (module, info) = validate(source, Capabilities::empty()).unwrap();
    let options = msl::Options { lang_version: (2, 4), ..Default::default() };
    let pipeline = msl::PipelineOptions {
        entry_point: Some((ShaderStage::Compute, entry.to_owned())),
        ..Default::default()
    };
    let (text, info) = msl::write_string(&module, &info, &options, &pipeline).unwrap();
    // The Metal pass-through route looks the function up by this name.
    assert_eq!(info.entry_point_names[0].as_ref().unwrap(), entry);
    text
}

const SPIRV_MAGIC: u32 = 0x0723_0203;

#[test]
fn double_float_shaders_translate_for_vulkan_and_metal() {
    let shaders = [
        (probe_source(Route::Plain), PROBE_ENTRY),
        (probe_source(Route::Guarded), PROBE_ENTRY),
        (elimination_source(Precision::DoubleFloat), ELIMINATION_ENTRY),
    ];
    for (source, entry) in shaders {
        assert_eq!(to_spirv(&source, entry, Capabilities::empty())[0], SPIRV_MAGIC);
        assert!(to_msl(&source, entry).contains(entry));
    }
}

#[test]
fn native_f64_needs_the_capability_and_translates_for_vulkan() {
    let source = elimination_source(Precision::Float64);
    assert!(validate(&source, Capabilities::empty()).is_err());
    let words = to_spirv(&source, ELIMINATION_ENTRY, Capabilities::FLOAT64);
    assert_eq!(words[0], SPIRV_MAGIC);
}

/// The guard only works if the key is read from memory. A constant would be folded away.
#[test]
fn the_guard_survives_translation() {
    let guarded = to_msl(&probe_source(Route::Guarded), PROBE_ENTRY);
    let body = guarded.split("float guard").nth(1).unwrap().split('}').next().unwrap();
    assert!(body.contains("guard_key") && body.contains('^'), "{body}");
    let plain = to_msl(&probe_source(Route::Plain), PROBE_ENTRY);
    assert!(!plain.split("float guard").nth(1).unwrap().split('}').next().unwrap().contains('^'));
}

/// WGSL leaves the rounding of these to the device, so exact results must not rest on them.
#[test]
fn double_float_shaders_avoid_operations_that_differ_between_gpus() {
    let sources = [probe_source(Route::Guarded), elimination_source(Precision::DoubleFloat)];
    for source in sources {
        let code: String =
            source.lines().map(|l| l.split("//").next().unwrap()).collect::<Vec<_>>().join("\n");
        for call in [" / ", "fma(", " sqrt(", " exp(", " log(", "inverseSqrt(", "round("] {
            assert!(!code.contains(call), "`{call}` in the shader");
        }
    }
}

#[test]
fn strict_metal_source_has_the_pragmas_and_needs_no_buffer_lengths() {
    let source = strict_source().unwrap();
    let pragmas = "\n#pragma METAL fp math_mode(safe)\n#pragma METAL fp contract(off)\n";
    let (before, after) = source.split_once(pragmas).unwrap();
    assert!(before.contains("#include <metal_stdlib>") && !before.contains("float "));
    assert!(after.contains(&format!("kernel void {PROBE_ENTRY}(")));
    // wgpu binds no buffer lengths for pass-through shaders, so none may be asked for.
    assert!(!source.contains("_buffer_sizes"));
    for slot in ["[[buffer(0)]]", "[[buffer(1)]]", "[[buffer(2)]]"] {
        assert_eq!(source.matches(slot).count(), 1, "{slot}");
    }
}
