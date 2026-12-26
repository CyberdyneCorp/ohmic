//! Many small dense linear systems of equal size, solved together.
//!
//! [`GpuSolver`] and [`CpuSolver`] implement the same trait. Whichever does the work, every
//! member's answer is checked in `f64` against the system as given, and an answer that fails is
//! computed again on the CPU. An answer that cannot be verified is reported, never returned.

mod batch;
mod cpu;
mod elimination;
mod gpu;
mod refine;
mod scaling;
mod split;

pub use batch::{BatchSolution, BatchSolver, DenseBatch, MemberStatus, Processor};
pub use cpu::CpuSolver;
pub use elimination::{Real, eliminate, tiny_pivot};
pub use gpu::{GpuSolver, GpuSolverOptions};

/// Largest accepted componentwise backward error: the answer solves a system whose every
/// coefficient lies this close, relatively, to the given one. Well above what double-float
/// arithmetic leaves, and far below any tolerance of a circuit simulation.
pub const DEFAULT_BACKWARD_ERROR: f64 = 1e-11;
