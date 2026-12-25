//! The probe kernel as Metal source that forbids fast maths, handed to the driver as it is.
//!
//! `wgpu` 31 always compiles Metal shaders with Apple's default options, and the default maths
//! mode is `fast`. No option of `wgpu` changes that, for its own shaders or for pass-through ones.
//! The Metal Shading Language Specification 4.1, section 1.6.3, documents two pragmas with the
//! same effect for the source they appear in.

use naga::back::msl;
use naga::valid::{Capabilities, ValidationFlags, Validator};
use ohmic_gpu::shader::{PROBE_ENTRY, Route, WORKGROUP_SIZE, probe_source};

/// Safe mode alone still permits fusing within an expression, hence the second line.
const STRICT: &str = "#pragma METAL fp math_mode(safe)\n#pragma METAL fp contract(off)\n";
const LAST_INCLUDE: &str = "#include <simd/simd.h>\n";

/// Translates the plain WGSL probe and makes it strict.
pub(crate) fn strict_source() -> Result<String, String> {
    let source = probe_source(Route::Plain);
    let module = naga::front::wgsl::parse_str(&source).map_err(|e| e.emit_to_string(&source))?;
    let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .map_err(|e| e.emit_to_string(&source))?;
    // wgpu gives the bindings of a stage consecutive buffer slots in the order of the layout.
    let mut resources = msl::EntryPointResources::default();
    for binding in 0..3u8 {
        let target =
            msl::BindTarget { buffer: Some(binding), mutable: binding > 0, ..Default::default() };
        let key = naga::ResourceBinding { group: 0, binding: u32::from(binding) };
        resources.resources.insert(key, target);
    }
    let options = msl::Options {
        lang_version: (2, 4),
        per_entry_point_map: [(PROBE_ENTRY.to_owned(), resources)].into(),
        fake_missing_bindings: false,
        ..Default::default()
    };
    let pipeline = msl::PipelineOptions {
        entry_point: Some((naga::ShaderStage::Compute, PROBE_ENTRY.to_owned())),
        ..Default::default()
    };
    let (text, _) =
        msl::write_string(&module, &info, &options, &pipeline).map_err(|e| e.to_string())?;
    let (head, body) = text
        .split_once(LAST_INCLUDE)
        .ok_or_else(|| format!("naga no longer writes `{}`", LAST_INCLUDE.trim()))?;
    Ok(format!("{head}{LAST_INCLUDE}{STRICT}{body}"))
}

/// Hands Metal source for the probe kernel to the driver. Errors arrive at the next use.
#[allow(unsafe_code, reason = "wgpu has no safe call that takes Metal source")]
pub(crate) fn compile(device: &wgpu::Device, source: String) -> wgpu::ShaderModule {
    let entry = wgpu::PassthroughShaderEntryPoint {
        name: PROBE_ENTRY.into(),
        workgroup_size: (WORKGROUP_SIZE, 1, 1),
    };
    let descriptor = wgpu::ShaderModuleDescriptorPassthrough {
        label: Some("strict probe"),
        entry_points: vec![entry].into(),
        msl: Some(source.into()),
        ..Default::default()
    };
    // SAFETY: wgpu asks that the source be valid for the driver and stay within its buffers. It
    // is naga's translation of a module that naga validated, plus two pragmas. Its arrays have
    // the fixed length of the buffers bound to them, and every index is below that length.
    unsafe { device.create_shader_module_passthrough(descriptor) }
}
