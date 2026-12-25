//! Checks, bit for bit, that a GPU performs double-float arithmetic as written.
//!
//! The error terms of double-float numbers are zero in exact arithmetic, so a compiler that
//! reorders or fuses operations removes them or changes them. WGSL permits both, therefore each
//! device has to be tested. The cases keep every intermediate value inside the normal range of
//! `f32`: flushing subnormal numbers is allowed and is not what is being tested.

use std::fmt;

use crate::context::{GpuContext, Job, Kernel, Params};
use crate::df::{Df32, two_prod, two_sum};
use crate::error::{GpuError, GpuResult};
use crate::random::SplitMix64;
use crate::shader::{PROBE_ENTRY, Route, probe_source};

/// Cases per operation. The shader's arrays have this length.
pub const CASES: usize = 4096;

/// An operation of `shaders/df.wgsl`, in the order of its selector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Operation {
    /// Error-free sum of two `f32`.
    TwoSum,
    /// Error-free product of two `f32`.
    TwoProduct,
    /// Addition.
    Add,
    /// Multiplication.
    Multiply,
    /// Division.
    Divide,
    /// Square root.
    SquareRoot,
    /// Exponential.
    Exponential,
    /// Natural logarithm.
    Logarithm,
}

impl Operation {
    /// Every operation.
    pub const ALL: [Self; 8] = [
        Self::TwoSum,
        Self::TwoProduct,
        Self::Add,
        Self::Multiply,
        Self::Divide,
        Self::SquareRoot,
        Self::Exponential,
        Self::Logarithm,
    ];

    /// The value of `params.size` that selects this operation in the shader.
    pub fn selector(self) -> u32 {
        self as u32
    }

    /// The correct result, computed on the CPU.
    pub fn reference(self, [a, b]: [Df32; 2]) -> Df32 {
        match self {
            Self::TwoSum => two_sum(a.hi, b.hi),
            Self::TwoProduct => two_prod(a.hi, b.hi),
            Self::Add => a + b,
            Self::Multiply => a * b,
            Self::Divide => a / b,
            Self::SquareRoot => a.sqrt(),
            Self::Exponential => a.exp(),
            Self::Logarithm => a.ln(),
        }
    }

    /// The same [`CASES`] operand pairs on every machine.
    pub fn cases(self) -> Vec<[Df32; 2]> {
        let mut rng = SplitMix64::new(0x6f68_6d69_6300 + u64::from(self.selector()));
        let mut draw = |i: usize| match self {
            // Close magnitudes cancel, distant ones exercise the low word.
            Self::TwoSum | Self::Add if i.is_multiple_of(2) => {
                let a = rng.magnitude(-20.0, 20.0);
                (a, a * rng.magnitude(-2.0, 2.0))
            }
            Self::TwoSum | Self::Add => (rng.magnitude(-20.0, 20.0), rng.magnitude(-20.0, 20.0)),
            Self::TwoProduct | Self::Multiply | Self::Divide => {
                (rng.magnitude(-25.0, 25.0), rng.magnitude(-25.0, 25.0))
            }
            Self::SquareRoot => (rng.magnitude(-50.0, 100.0).abs(), 0.0),
            Self::Exponential => (rng.uniform(-40.0, 88.0), 0.0),
            Self::Logarithm if i.is_multiple_of(2) => (rng.uniform(0.5, 2.0), 0.0),
            Self::Logarithm => (rng.magnitude(-60.0, 100.0).abs(), 0.0),
        };
        (0..CASES)
            .map(|i| {
                let (a, b) = draw(i);
                [Df32::from_f64(a), Df32::from_f64(b)]
            })
            .collect()
    }
}

impl fmt::Display for Operation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TwoSum => "error-free sum",
            Self::TwoProduct => "error-free product",
            Self::Add => "add",
            Self::Multiply => "multiply",
            Self::Divide => "divide",
            Self::SquareRoot => "square root",
            Self::Exponential => "exponential",
            Self::Logarithm => "logarithm",
        })
    }
}

/// A case where the GPU and the reference disagree.
#[derive(Clone, Copy, Debug)]
pub struct Mismatch {
    /// The operands.
    pub operands: [Df32; 2],
    /// The GPU's result.
    pub got: Df32,
    /// The reference result.
    pub want: Df32,
}

/// How one operation did.
#[derive(Clone, Debug)]
pub struct OperationReport {
    /// The operation.
    pub operation: Operation,
    /// How many of the [`CASES`] differ in any bit.
    pub mismatches: usize,
    /// The first difference.
    pub first: Option<Mismatch>,
}

/// How a shader route did on one device.
#[derive(Clone, Debug)]
pub struct ProbeReport {
    /// One entry for each operation, in the order of [`Operation::ALL`].
    pub operations: Vec<OperationReport>,
}

impl ProbeReport {
    /// Whether every operation was tested and every result agrees in every bit.
    pub fn passed(&self) -> bool {
        self.operations.len() == Operation::ALL.len()
            && self.operations.iter().all(|report| report.mismatches == 0)
    }

    /// The first difference, or nothing after a pass.
    pub fn first_failure(&self) -> Option<String> {
        let failed = self.operations.iter().find(|report| report.mismatches > 0)?;
        Some(failed.to_string())
    }
}

impl fmt::Display for OperationReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(Mismatch { operands: [a, b], got, want }) = self.first else {
            return write!(f, "{}: {CASES} of {CASES} identical", self.operation);
        };
        let bits = |x: Df32| format!("{:08x}:{:08x}", x.hi.to_bits(), x.lo.to_bits());
        write!(
            f,
            "{}: {} of {CASES} differ, first for ({}, {}): got {}, want {}",
            self.operation,
            self.mismatches,
            bits(a),
            bits(b),
            bits(got),
            bits(want)
        )
    }
}

/// Probes the WGSL route that `wgpu` translates for the device.
pub fn probe_route(context: &GpuContext, route: Route) -> GpuResult<ProbeReport> {
    let kernel = context.kernel(&probe_source(route), PROBE_ENTRY)?;
    probe_kernel(context, &kernel)
}

/// Probes a module that the caller compiled, for example a pass-through one.
///
/// It must have the bindings of [`probe_source`] and an entry point called [`PROBE_ENTRY`].
pub fn probe_module(context: &GpuContext, module: &wgpu::ShaderModule) -> GpuResult<ProbeReport> {
    let kernel = context.kernel_from_module(module, PROBE_ENTRY)?;
    probe_kernel(context, &kernel)
}

/// Fails unless the guarded route, which the solvers use, is exact on this device.
pub fn require_strict(context: &GpuContext) -> GpuResult<()> {
    let report = probe_route(context, Route::Guarded)?;
    match report.first_failure() {
        None => Ok(()),
        Some(detail) => Err(GpuError::NotStrict { adapter: context.report().name.clone(), detail }),
    }
}

fn probe_kernel(context: &GpuContext, kernel: &Kernel) -> GpuResult<ProbeReport> {
    let operations = Operation::ALL.map(|operation| probe_operation(context, kernel, operation));
    let operations = operations.into_iter().collect::<GpuResult<_>>()?;
    Ok(ProbeReport { operations })
}

fn probe_operation(
    context: &GpuContext,
    kernel: &Kernel,
    operation: Operation,
) -> GpuResult<OperationReport> {
    let cases = operation.cases();
    let params =
        Params { size: operation.selector(), count: CASES as u32, guard_key: 0, tiny_pivot: 0.0 };
    // No reference result is NaN, so a kernel that never runs cannot pass.
    let untouched = vec![Df32::from_f64(f64::NAN); CASES];
    let output = context.run(
        kernel,
        &Job {
            params,
            data: bytemuck::cast_slice(&cases),
            read_data: 0..0,
            results: bytemuck::cast_slice(&untouched),
        },
    )?;
    let got: Vec<Df32> = bytemuck::pod_collect_to_vec(&output.results);
    Ok(compare(operation, &cases, &got))
}

/// Compares results with the reference in every bit.
pub fn compare(operation: Operation, cases: &[[Df32; 2]], got: &[Df32]) -> OperationReport {
    let bits = |x: Df32| (x.hi.to_bits(), x.lo.to_bits());
    let mut report = OperationReport { operation, mismatches: 0, first: None };
    for (index, &operands) in cases.iter().enumerate() {
        let want = operation.reference(operands);
        // A result that is missing altogether counts as wrong.
        let got = got.get(index).copied().unwrap_or(Df32::from_f64(f64::NAN));
        if bits(got) != bits(want) {
            report.mismatches += 1;
            report.first.get_or_insert(Mismatch { operands, got, want });
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_are_finite_and_use_the_low_word() {
        for operation in Operation::ALL {
            let results: Vec<_> =
                operation.cases().into_iter().map(|case| operation.reference(case)).collect();
            assert_eq!(results.len(), CASES);
            assert!(results.iter().all(|r| r.is_finite()), "{operation}");
            // Were the low words mostly zero, a lossy GPU could pass.
            let informative = results.iter().filter(|r| r.lo != 0.0).count();
            assert!(informative > CASES / 2, "{operation}: only {informative}");
        }
    }

    #[test]
    fn one_wrong_bit_or_a_missing_result_fails() {
        let operation = Operation::Multiply;
        let cases = operation.cases();
        let mut got: Vec<_> = cases.iter().map(|&case| operation.reference(case)).collect();
        assert_eq!(compare(operation, &cases, &got).mismatches, 0);
        got[9].lo = f32::from_bits(got[9].lo.to_bits() ^ 1);
        got.pop();
        let report = compare(operation, &cases, &got);
        assert_eq!(report.mismatches, 2);
        assert!(!ProbeReport { operations: vec![report] }.passed());
    }

    #[test]
    fn a_probe_that_skipped_operations_does_not_pass() {
        assert!(!ProbeReport { operations: vec![] }.passed());
    }
}
