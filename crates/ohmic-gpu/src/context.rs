//! An open device and the one way kernels run on it.

use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError, mpsc};

use bytemuck::{Pod, Zeroable};
use wgpu::{BufferUsages, Features};

use crate::adapter::{AdapterReport, GpuAdapter};
use crate::error::{GpuError, GpuResult};
use crate::shader::WORKGROUP_SIZE;

/// The uniform block of `shaders/params.wgsl`.
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub(crate) struct Params {
    pub(crate) size: u32,
    pub(crate) count: u32,
    /// Must be zero: `guard` in the shader is the identity only then.
    pub(crate) guard_key: u32,
    pub(crate) tiny_pivot: f32,
}

/// One dispatch. Both buffers can be read and written by the kernel.
pub(crate) struct Job<'a> {
    pub(crate) params: Params,
    /// Contents of binding 1.
    pub(crate) data: &'a [u8],
    /// The bytes of binding 1 to read back.
    pub(crate) read_data: Range<usize>,
    /// Contents of binding 2, which is read back whole.
    pub(crate) results: &'a [u8],
}

/// What a dispatch left in its buffers.
pub(crate) struct JobOutput {
    pub(crate) data: Vec<u8>,
    pub(crate) results: Vec<u8>,
}

/// A compiled kernel with the bindings of `shaders/params.wgsl`.
#[derive(Debug)]
pub(crate) struct Kernel {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
}

/// A GPU that is ready to run kernels.
#[derive(Debug)]
pub struct GpuContext {
    device: wgpu::Device,
    queue: wgpu::Queue,
    report: AdapterReport,
    /// Failures arrive through callbacks. The first one is kept for the next check.
    fault: Arc<Mutex<Option<String>>>,
}

impl GpuContext {
    /// Opens an adapter with 64-bit floats and pass-through shaders wherever it has them.
    pub fn open(gpu: &GpuAdapter) -> GpuResult<Self> {
        let descriptor = wgpu::DeviceDescriptor {
            label: Some("ohmic"),
            required_features: gpu.adapter.features()
                & (Features::SHADER_F64 | Features::PASSTHROUGH_SHADERS),
            // The defaults cap storage bindings at 128 MiB, whatever the hardware allows.
            required_limits: gpu.adapter.limits(),
            ..Default::default()
        };
        let (device, queue) =
            pollster::block_on(gpu.adapter.request_device(&descriptor)).map_err(|error| {
                GpuError::Device { adapter: gpu.report.name.clone(), message: error.to_string() }
            })?;
        Self::from_device(device, queue)
    }

    /// Wraps a device that the caller opened. Its error handlers are replaced.
    pub fn from_device(device: wgpu::Device, queue: wgpu::Queue) -> GpuResult<Self> {
        let report =
            AdapterReport::new(&device.adapter_info(), device.features(), &device.limits());
        if report.limits.invocations_per_workgroup < WORKGROUP_SIZE {
            return Err(GpuError::Unsupported {
                adapter: report.name,
                missing: format!("workgroups of {WORKGROUP_SIZE} invocations"),
            });
        }
        let fault = Arc::new(Mutex::new(None));
        let keep_first = |fault: &Arc<Mutex<Option<String>>>, message: String| {
            fault.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert(message);
        };
        // Without a handler, wgpu ends the process on any error.
        let slot = Arc::clone(&fault);
        device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
            keep_first(&slot, error.to_string());
        }));
        let slot = Arc::clone(&fault);
        device.set_device_lost_callback(move |reason, message| {
            keep_first(&slot, format!("device lost ({reason:?}): {message}"));
        });
        Ok(Self { device, queue, report, fault })
    }

    /// What the device can do.
    pub fn report(&self) -> &AdapterReport {
        &self.report
    }

    /// The device, for creating pass-through shader modules.
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// Compiles WGSL and builds a kernel from it.
    pub(crate) fn kernel(&self, source: &str, entry: &str) -> GpuResult<Kernel> {
        let module = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(entry),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        self.check().map_err(|error| {
            // The error itself only says that there are compile messages.
            let info = pollster::block_on(module.get_compilation_info());
            let messages: Vec<_> = info.messages.into_iter().map(|m| m.message).collect();
            self.device_error(format!("{error}: {}", messages.join("; ")))
        })?;
        self.kernel_from_module(&module, entry)
    }

    /// Builds a kernel from a compiled module. Any compile error so far is reported here.
    pub(crate) fn kernel_from_module(
        &self,
        module: &wgpu::ShaderModule,
        entry: &str,
    ) -> GpuResult<Kernel> {
        let storage = wgpu::BufferBindingType::Storage { read_only: false };
        let entries = [wgpu::BufferBindingType::Uniform, storage, storage];
        let mut binding = 0..;
        let entries = entries.map(|ty| wgpu::BindGroupLayoutEntry {
            binding: binding.next().unwrap_or_default(),
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        });
        let layout = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(entry),
            entries: &entries,
        });
        let pipeline_layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(entry),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(entry),
            layout: Some(&pipeline_layout),
            module,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        self.check()?;
        Ok(Kernel { pipeline, layout })
    }

    /// Runs one kernel over `job.params.count` invocations and waits for its output.
    pub(crate) fn run(&self, kernel: &Kernel, job: &Job<'_>) -> GpuResult<JobOutput> {
        let storage = BufferUsages::STORAGE | BufferUsages::COPY_SRC;
        let params = self.filled(bytemuck::bytes_of(&job.params), BufferUsages::UNIFORM);
        let data = self.filled(job.data, storage);
        let results = self.filled(job.results, storage);
        let data_length = job.read_data.len() as u64;
        let results_length = job.results.len() as u64;
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("read back"),
            size: data_length + results_length,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let buffers = [&params, &data, &results];
        let mut binding = 0..;
        let entries = buffers.map(|buffer| wgpu::BindGroupEntry {
            binding: binding.next().unwrap_or_default(),
            resource: buffer.as_entire_binding(),
        });
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &kernel.layout,
            entries: &entries,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&kernel.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(job.params.count.div_ceil(WORKGROUP_SIZE), 1, 1);
        }
        encoder.copy_buffer_to_buffer(&data, job.read_data.start as u64, &staging, 0, data_length);
        encoder.copy_buffer_to_buffer(&results, 0, &staging, data_length, results_length);
        self.queue.submit([encoder.finish()]);
        let mut bytes = self.read(&staging)?;
        let results = bytes.split_off(job.read_data.len());
        Ok(JobOutput { data: bytes, results })
    }

    fn filled(&self, contents: &[u8], usage: BufferUsages) -> wgpu::Buffer {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: contents.len() as u64,
            usage: usage | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&buffer, 0, contents);
        buffer
    }

    fn read(&self, staging: &wgpu::Buffer) -> GpuResult<Vec<u8>> {
        // Mapping a buffer that never became valid would only hide the first error.
        self.check()?;
        let (sender, receiver) = mpsc::channel();
        staging.map_async(wgpu::MapMode::Read, .., move |outcome| {
            // The receiver outlives the wait below, so a failed send means nobody is waiting.
            drop(sender.send(outcome));
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| self.device_error(error.to_string()))?;
        self.check()?;
        match receiver.try_recv() {
            Ok(Ok(())) => {}
            Ok(Err(error)) => return Err(self.device_error(error.to_string())),
            Err(_) => return Err(self.device_error("the results never arrived".to_owned())),
        }
        let view =
            staging.get_mapped_range(..).map_err(|error| self.device_error(error.to_string()))?;
        Ok(view.to_vec())
    }

    /// Reports the first failure since the last check.
    fn check(&self) -> GpuResult<()> {
        let fault = self.fault.lock().unwrap_or_else(PoisonError::into_inner).take();
        fault.map_or(Ok(()), |message| Err(self.device_error(message)))
    }

    fn device_error(&self, message: String) -> GpuError {
        GpuError::Device { adapter: self.report.name.clone(), message }
    }
}
