//! Shared by all steps of the compiler.

use ohmic_veriloga::Problem;

/// What a step of the compiler returns. The box keeps the good case small.
pub(crate) type Checked<T> = Result<T, Box<Problem>>;
