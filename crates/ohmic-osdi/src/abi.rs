//! The binary interface of OSDI 0.3 and 0.4, as Rust declarations.
//!
//! OSDI is the interface between circuit simulators and models that OpenVAF
//! compiles from Verilog-A. The layout below was written for this crate to
//! match the header `osdi.h` that ngspice ships (Copyright 2022 SemiMod GmbH,
//! Mozilla Public License 2.0). Nothing here is copied from that file; the
//! names are those of the interface.

#![allow(
    dead_code,
    unreachable_pub,
    reason = "this declares the whole interface; the test library uses what the host does not"
)]

use std::ffi::{c_char, c_void};

/// An offset or node that does not exist.
pub const NONE: u32 = u32::MAX;

pub const PARAMETER_TYPE_MASK: u32 = 3;
pub const PARAMETER_REAL: u32 = 0;
pub const PARAMETER_INTEGER: u32 = 1;
pub const PARAMETER_TEXT: u32 = 2;
pub const PARAMETER_INSTANCE: u32 = 1 << 30;
pub const PARAMETER_OUTPUT: u32 = 2 << 30;

pub const ACCESS_READ: u32 = 0;
pub const ACCESS_SET: u32 = 1;
pub const ACCESS_INSTANCE: u32 = 4;

pub const CALC_RESIST_RESIDUAL: u32 = 1;
pub const CALC_REACT_RESIDUAL: u32 = 2;
pub const CALC_RESIST_JACOBIAN: u32 = 4;
pub const CALC_REACT_JACOBIAN: u32 = 8;
pub const CALC_NOISE: u32 = 16;
pub const CALC_OP: u32 = 32;
pub const CALC_RESIST_LIM_RHS: u32 = 64;
pub const CALC_REACT_LIM_RHS: u32 = 128;
pub const ENABLE_LIM: u32 = 256;
pub const INIT_LIM: u32 = 512;
pub const ANALYSIS_NOISE: u32 = 1024;
pub const ANALYSIS_DC: u32 = 2048;
pub const ANALYSIS_AC: u32 = 4096;
pub const ANALYSIS_TRAN: u32 = 8192;
pub const ANALYSIS_IC: u32 = 16384;
pub const ANALYSIS_STATIC: u32 = 32768;

pub const RETURN_LIMITED: u32 = 1;
pub const RETURN_FATAL: u32 = 2;
pub const RETURN_FINISH: u32 = 4;
pub const RETURN_STOP: u32 = 8;

pub const LOG_LEVEL_MASK: u32 = 7;
pub const LOG_WARNING: u32 = 3;
pub const LOG_ERROR: u32 = 4;
pub const LOG_FATAL: u32 = 5;
pub const LOG_FORMAT_FAILED: u32 = 16;

pub const INIT_OUT_OF_BOUNDS: u32 = 1;
pub const NOISE_TABLE: u32 = 2;

/// Data of an instance or model, or the handle passed back to [`LogFn`].
pub type Data = *mut c_void;

/// `$display` and its relatives call this with the handle, text and level.
pub type LogFn = extern "C" fn(Data, *const c_char, u32);
pub type AccessFn = unsafe extern "C" fn(Data, Data, u32, u32) -> *mut c_void;
pub type SetupModelFn = unsafe extern "C" fn(Data, Data, *mut SimParas, *mut InitInfo);
pub type SetupInstanceFn =
    unsafe extern "C" fn(Data, Data, Data, f64, u32, *mut SimParas, *mut InitInfo);
pub type EvalFn = unsafe extern "C" fn(Data, Data, Data, *mut SimInfo) -> u32;
pub type NoiseFn = unsafe extern "C" fn(Data, Data, f64, *mut f64);
/// Adds a vector over the unknowns of the circuit.
pub type LoadVectorFn = unsafe extern "C" fn(Data, Data, *mut f64);
/// The same, given the present solution.
pub type LoadRhsFn = unsafe extern "C" fn(Data, Data, *mut f64, *mut f64);
/// The same, given the factor on charges too.
pub type LoadRhsTranFn = unsafe extern "C" fn(Data, Data, *mut f64, *mut f64, f64);
/// Adds the matrix through the pointers in the instance.
pub type LoadMatrixFn = unsafe extern "C" fn(Data, Data);
/// The same, times a factor.
pub type LoadScaledMatrixFn = unsafe extern "C" fn(Data, Data, f64);
pub type GivenFn = unsafe extern "C" fn(Data, u32) -> u32;
pub type WriteMatrixFn = unsafe extern "C" fn(Data, Data, *mut f64);
pub type LoadMatrixOffsetFn = unsafe extern "C" fn(Data, Data, usize);
pub type NoiseParametersFn = unsafe extern "C" fn(Data, Data, *mut f64, *mut f64);

/// Values for `$simparam`. Name lists end with a null pointer.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SimParas {
    pub names: *mut *const c_char,
    pub vals: *mut f64,
    pub names_str: *mut *const c_char,
    pub vals_str: *mut *const c_char,
}

/// What [`EvalFn`] reads and where it keeps the state of `$limit`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SimInfo {
    pub paras: SimParas,
    pub abstime: f64,
    pub prev_solve: *mut f64,
    pub prev_state: *mut f64,
    pub next_state: *mut f64,
    pub flags: u32,
}

/// One error of a setup function. For [`INIT_OUT_OF_BOUNDS`] the payload is
/// the number of a parameter.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct InitError {
    pub code: u32,
    pub parameter: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct InitInfo {
    pub flags: u32,
    pub num_errors: u32,
    pub errors: *mut InitError,
}

/// Two nodes. The second may be [`NONE`] for ground.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NodePair {
    pub first: u32,
    pub second: u32,
}

/// The derivative of the equation `nodes.first` by the unknown `nodes.second`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct JacobianEntry {
    pub nodes: NodePair,
    /// Where the instance keeps the pointer for the charge part.
    pub react_ptr_off: u32,
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Node {
    pub name: *const c_char,
    pub units: *const c_char,
    pub residual_units: *const c_char,
    pub resist_residual_off: u32,
    pub react_residual_off: u32,
    pub resist_limit_rhs_off: u32,
    pub react_limit_rhs_off: u32,
    /// Whether the unknown is a branch current. It is a C `bool`.
    pub is_flow: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ParamOpvar {
    /// The name and then `num_alias` other names.
    pub name: *const *const c_char,
    pub num_alias: u32,
    pub description: *const c_char,
    pub units: *const c_char,
    pub flags: u32,
    /// Elements of an array, or 0.
    pub len: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NoiseSource {
    pub name: *const c_char,
    pub nodes: NodePair,
}

/// A function that models call through `$limit`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct LimFunction {
    pub name: *const c_char,
    pub num_args: u32,
    pub func_ptr: *mut c_void,
}

/// One compiled module, as of version 0.3.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Descriptor {
    pub name: *const c_char,
    pub num_nodes: u32,
    pub num_terminals: u32,
    pub nodes: *const Node,
    pub num_jacobian_entries: u32,
    pub jacobian_entries: *const JacobianEntry,
    pub num_collapsible: u32,
    pub collapsible: *const NodePair,
    pub collapsed_offset: u32,
    pub noise_sources: *const NoiseSource,
    pub num_noise_src: u32,
    /// Instance and model parameters together.
    pub num_params: u32,
    pub num_instance_params: u32,
    pub num_opvars: u32,
    /// Instance parameters, model parameters, then operating-point variables.
    pub param_opvar: *const ParamOpvar,
    pub node_mapping_offset: u32,
    pub jacobian_ptr_resist_offset: u32,
    pub num_states: u32,
    pub state_idx_off: u32,
    pub bound_step_offset: u32,
    pub instance_size: u32,
    pub model_size: u32,
    pub access: Option<AccessFn>,
    pub setup_model: Option<SetupModelFn>,
    pub setup_instance: Option<SetupInstanceFn>,
    pub eval: Option<EvalFn>,
    pub load_noise: Option<NoiseFn>,
    pub load_residual_resist: Option<LoadVectorFn>,
    pub load_residual_react: Option<LoadVectorFn>,
    pub load_limit_rhs_resist: Option<LoadVectorFn>,
    pub load_limit_rhs_react: Option<LoadVectorFn>,
    pub load_spice_rhs_dc: Option<LoadRhsFn>,
    pub load_spice_rhs_tran: Option<LoadRhsTranFn>,
    pub load_jacobian_resist: Option<LoadMatrixFn>,
    pub load_jacobian_react: Option<LoadScaledMatrixFn>,
    pub load_jacobian_tran: Option<LoadScaledMatrixFn>,
}

/// What version 0.4 adds to the end of a [`Descriptor`].
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Descriptor04 {
    pub base: Descriptor,
    pub given_flag_model: Option<GivenFn>,
    pub given_flag_instance: Option<GivenFn>,
    pub num_resistive_jacobian_entries: u32,
    pub num_reactive_jacobian_entries: u32,
    pub write_jacobian_array_resist: Option<WriteMatrixFn>,
    pub write_jacobian_array_react: Option<WriteMatrixFn>,
    pub num_inputs: u32,
    pub inputs: *const NodePair,
    pub load_jacobian_with_offset_resist: Option<LoadMatrixOffsetFn>,
    pub load_jacobian_with_offset_react: Option<LoadMatrixOffsetFn>,
    pub unknown_nature: *const c_void,
    pub residual_nature: *const c_void,
    /// One entry for each noise source.
    pub noise_source_type: *const u32,
    pub load_noise_params: Option<NoiseParametersFn>,
}
