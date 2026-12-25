//! Finding GPUs and describing what they can do.
//!
//! Only Vulkan and Metal are searched. On Windows the same card would also appear through
//! Direct3D 12 and OpenGL, neither of which offers 64-bit floats in `wgpu` 31.

use std::fmt;

use wgpu::{Backend, Backends, DeviceType, Features, Limits};

use crate::error::{GpuError, GpuResult};

/// Who made an adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Vendor {
    /// NVIDIA.
    Nvidia,
    /// AMD.
    Amd,
    /// Apple.
    Apple,
    /// Intel.
    Intel,
    /// Any other vendor, by the identifier its driver reports. Zero means none was reported.
    Other(u32),
}

impl Vendor {
    /// Metal reports no vendor identifier, so the name decides there.
    fn identify(id: u32, name: &str) -> Self {
        match id {
            0x10de => Self::Nvidia,
            0x1002 | 0x1022 => Self::Amd,
            0x106b => Self::Apple,
            0x8086 => Self::Intel,
            0 if name.starts_with("Apple") => Self::Apple,
            0 if name.starts_with("AMD") => Self::Amd,
            0 if name.starts_with("Intel") => Self::Intel,
            0 if name.starts_with("NVIDIA") => Self::Nvidia,
            other => Self::Other(other),
        }
    }
}

impl fmt::Display for Vendor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Nvidia => f.write_str("NVIDIA"),
            Self::Amd => f.write_str("AMD"),
            Self::Apple => f.write_str("Apple"),
            Self::Intel => f.write_str("Intel"),
            Self::Other(id) => write!(f, "other ({id:#06x})"),
        }
    }
}

/// What does the work behind an adapter. Ordered from the least to the most preferred.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AdapterKind {
    /// A driver that runs shaders on the CPU, such as llvmpipe or SwiftShader.
    Software,
    /// The driver does not say.
    Unknown,
    /// A GPU shared by a virtual machine.
    Virtual,
    /// A GPU that shares memory with the CPU.
    Integrated,
    /// A separate card.
    Discrete,
}

impl AdapterKind {
    fn classify(kind: DeviceType, backend: Backend, name: &str) -> Self {
        // Paravirtual drivers report a virtual GPU even when the host only has an emulation, but
        // they put the host renderer in the name.
        let name = name.to_lowercase();
        let emulated = ["llvmpipe", "lavapipe", "swiftshader", "softpipe", "software"];
        if backend == Backend::Noop || emulated.iter().any(|word| name.contains(word)) {
            return Self::Software;
        }
        match kind {
            DeviceType::Cpu => Self::Software,
            DeviceType::Other => Self::Unknown,
            DeviceType::VirtualGpu => Self::Virtual,
            DeviceType::IntegratedGpu => Self::Integrated,
            DeviceType::DiscreteGpu => Self::Discrete,
        }
    }
}

impl fmt::Display for AdapterKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Software => "software emulation on the CPU",
            Self::Unknown => "unknown kind",
            Self::Virtual => "virtual GPU",
            Self::Integrated => "integrated GPU",
            Self::Discrete => "discrete GPU",
        })
    }
}

/// The limits that decide how a batch is split.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdapterLimits {
    /// Largest buffer in bytes.
    pub buffer_size: u64,
    /// Largest part of a buffer a shader can see, in bytes.
    pub storage_binding_size: u64,
    /// Most workgroups along one dimension of a dispatch.
    pub workgroups_per_dimension: u32,
    /// Most invocations in one workgroup.
    pub invocations_per_workgroup: u32,
}

impl From<&Limits> for AdapterLimits {
    fn from(limits: &Limits) -> Self {
        Self {
            buffer_size: limits.max_buffer_size,
            storage_binding_size: limits.max_storage_buffer_binding_size,
            workgroups_per_dimension: limits.max_compute_workgroups_per_dimension,
            invocations_per_workgroup: limits
                .max_compute_invocations_per_workgroup
                .min(limits.max_compute_workgroup_size_x),
        }
    }
}

/// What is known about an adapter before opening it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterReport {
    /// The name given by the driver.
    pub name: String,
    /// The interface it is reached through.
    pub backend: Backend,
    /// Who made it.
    pub vendor: Vendor,
    /// The vendor's identifier of the model, zero on Metal.
    pub device_id: u32,
    /// Whether it is hardware, and of which kind.
    pub kind: AdapterKind,
    /// Driver name and version, empty on Metal.
    pub driver: String,
    /// Whether shaders can use 64-bit floats.
    pub float64: bool,
    /// Whether shaders can be handed to the driver without translation.
    pub pass_through: bool,
    /// The limits that matter to batches.
    pub limits: AdapterLimits,
}

impl AdapterReport {
    pub(crate) fn new(info: &wgpu::AdapterInfo, features: Features, limits: &Limits) -> Self {
        let driver = format!("{} {}", info.driver, info.driver_info).trim().to_owned();
        Self {
            name: info.name.clone(),
            backend: info.backend,
            vendor: Vendor::identify(info.vendor, &info.name),
            device_id: info.device,
            kind: AdapterKind::classify(info.device_type, info.backend, &info.name),
            driver,
            float64: features.contains(Features::SHADER_F64),
            pass_through: features.contains(Features::PASSTHROUGH_SHADERS),
            limits: AdapterLimits::from(limits),
        }
    }

    /// Whether the CPU does the work.
    pub fn is_software(&self) -> bool {
        self.kind == AdapterKind::Software
    }
}

impl fmt::Display for AdapterReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let yes_no = |b| if b { "yes" } else { "no" };
        let driver = if self.driver.is_empty() { "not reported" } else { &self.driver };
        writeln!(f, "{} ({}, {})", self.name, self.backend, self.kind)?;
        writeln!(f, "  vendor {}, device {:#06x}", self.vendor, self.device_id)?;
        writeln!(f, "  driver {driver}")?;
        writeln!(f, "  64-bit floats: {}", yes_no(self.float64))?;
        writeln!(f, "  pass-through shaders: {}", yes_no(self.pass_through))?;
        write!(
            f,
            "  limits: buffer {} bytes, storage binding {} bytes, {} workgroups a dimension, \
             {} invocations a workgroup",
            self.limits.buffer_size,
            self.limits.storage_binding_size,
            self.limits.workgroups_per_dimension,
            self.limits.invocations_per_workgroup
        )
    }
}

/// An adapter that can be opened, with its description.
#[derive(Clone, Debug)]
pub struct GpuAdapter {
    pub(crate) adapter: wgpu::Adapter,
    /// What it can do.
    pub report: AdapterReport,
}

/// Which adapter to use.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdapterChoice {
    /// Part of the adapter's name, in any letter case. Without one, the most capable kind wins.
    pub name: Option<String>,
    /// Accept CPU emulation. It is slower than the CPU path and useful only for testing.
    pub allow_software: bool,
}

/// Every Vulkan and Metal adapter, software emulation included.
pub fn list_adapters() -> Vec<GpuAdapter> {
    let backends = Backends::VULKAN | Backends::METAL;
    let descriptor = wgpu::InstanceDescriptor {
        backends,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    };
    let instance = wgpu::Instance::new(descriptor);
    pollster::block_on(instance.enumerate_adapters(backends))
        .into_iter()
        .map(|adapter| {
            let report =
                AdapterReport::new(&adapter.get_info(), adapter.features(), &adapter.limits());
            GpuAdapter { adapter, report }
        })
        .collect()
}

/// Finds the adapter to use, or says why there is none.
pub fn find_adapter(choice: &AdapterChoice) -> GpuResult<GpuAdapter> {
    let mut adapters = list_adapters();
    let reports: Vec<_> = adapters.iter().map(|a| &a.report).collect();
    let index = choose(&reports, choice)?;
    Ok(adapters.swap_remove(index))
}

fn choose(reports: &[&AdapterReport], choice: &AdapterChoice) -> GpuResult<usize> {
    let names = |software: bool| -> Vec<String> {
        let kept = reports.iter().filter(|r| r.is_software() == software || choice.allow_software);
        kept.map(|r| r.name.clone()).collect()
    };
    let allowed = |r: &AdapterReport| choice.allow_software || !r.is_software();
    if !reports.iter().any(|r| allowed(r)) {
        return Err(GpuError::NoGpu { software: names(true) });
    }
    let wanted = choice.name.as_deref().unwrap_or_default().to_lowercase();
    let mut best: Option<(usize, AdapterKind)> = None;
    for (index, report) in reports.iter().enumerate() {
        let matches = report.name.to_lowercase().contains(&wanted);
        let better = best.is_none_or(|(_, kind)| report.kind > kind);
        if allowed(report) && matches && better {
            best = Some((index, report.kind));
        }
    }
    best.map(|(index, _)| index)
        .ok_or_else(|| GpuError::NoMatch { wanted, available: names(false) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(name: &str, kind: DeviceType) -> AdapterReport {
        let mut info = wgpu::AdapterInfo::new(kind, Backend::Vulkan);
        name.clone_into(&mut info.name);
        AdapterReport::new(&info, Features::SHADER_F64, &Limits::default())
    }

    fn pick(reports: &[AdapterReport], choice: &AdapterChoice) -> GpuResult<usize> {
        choose(&reports.iter().collect::<Vec<_>>(), choice)
    }

    #[test]
    fn software_alone_is_an_error_that_names_it() {
        let reports = [report("llvmpipe (LLVM 19)", DeviceType::Cpu)];
        let error = pick(&reports, &AdapterChoice::default()).unwrap_err();
        assert_eq!(error, GpuError::NoGpu { software: vec!["llvmpipe (LLVM 19)".into()] });
        let testing = AdapterChoice { allow_software: true, ..Default::default() };
        assert_eq!(pick(&reports, &testing), Ok(0));
        assert_eq!(pick(&[], &testing), Err(GpuError::NoGpu { software: vec![] }));
    }

    #[test]
    fn asking_for_software_by_name_is_refused_unless_allowed() {
        let reports =
            [report("GPU", DeviceType::DiscreteGpu), report("SwiftShader", DeviceType::Cpu)];
        let mut choice = AdapterChoice { name: Some("swift".into()), allow_software: false };
        let error = pick(&reports, &choice).unwrap_err();
        assert_eq!(
            error,
            GpuError::NoMatch { wanted: "swift".into(), available: vec!["GPU".into()] }
        );
        choice.allow_software = true;
        assert_eq!(pick(&reports, &choice), Ok(1));
    }

    #[test]
    fn a_card_beats_an_integrated_gpu() {
        let reports = [
            report("Intel UHD", DeviceType::IntegratedGpu),
            report("GeForce", DeviceType::DiscreteGpu),
            report("Radeon", DeviceType::DiscreteGpu),
        ];
        assert_eq!(pick(&reports, &AdapterChoice::default()), Ok(1));
        let choice = AdapterChoice { name: Some("RADEON".into()), allow_software: false };
        assert_eq!(pick(&reports, &choice), Ok(2));
    }

    #[test]
    fn emulation_behind_a_virtual_gpu_is_software() {
        let reports = [report("Virtio-GPU Venus (llvmpipe (LLVM 19))", DeviceType::VirtualGpu)];
        assert!(reports[0].is_software());
    }

    #[test]
    fn metal_vendors_come_from_the_name() {
        assert_eq!(Vendor::identify(0, "Apple M4 Max"), Vendor::Apple);
        assert_eq!(Vendor::identify(0, "AMD Radeon Pro 5500M"), Vendor::Amd);
        assert_eq!(Vendor::identify(0x10de, "NVIDIA GeForce RTX 4090"), Vendor::Nvidia);
        assert_eq!(Vendor::identify(0x5143, "Adreno"), Vendor::Other(0x5143));
    }

    #[test]
    fn the_real_search_returns_hardware_or_an_error() {
        match find_adapter(&AdapterChoice::default()) {
            Ok(found) => assert!(!found.report.is_software()),
            Err(error) => assert!(matches!(error, GpuError::NoGpu { .. }), "{error}"),
        }
    }
}
