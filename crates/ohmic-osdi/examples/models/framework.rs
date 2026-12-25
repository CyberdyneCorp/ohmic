//! What a compiler would generate: storage, and functions that only move
//! results from there to the simulator.

use std::cell::UnsafeCell;
use std::ffi::{CStr, c_char, c_void};
use std::ptr;

use super::Shared;
use super::abi::*;

pub const NODES: usize = 3;
pub const ENTRIES: usize = 7;
pub const SLOTS: usize = 12;

/// Room for a number, whole number or pointer.
#[repr(C, align(8))]
#[derive(Clone, Copy)]
pub struct Slot([u8; 8]);

impl Slot {
    pub fn real(self) -> f64 {
        f64::from_ne_bytes(self.0)
    }

    pub fn integer(self) -> i32 {
        i32::from_ne_bytes([self.0[0], self.0[1], self.0[2], self.0[3]])
    }

    pub fn set(&mut self, value: f64) {
        self.0 = value.to_ne_bytes();
    }
}

/// What one evaluation finds, by node and by entry of the matrix.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Results {
    pub f: [f64; NODES],
    pub q: [f64; NODES],
    /// Corrections for limited voltages: derivative times distance.
    pub lim_f: [f64; NODES],
    pub lim_q: [f64; NODES],
    pub g: [f64; ENTRIES],
    pub c: [f64; ENTRIES],
    /// Density at 1 Hz and exponent.
    pub noise: [[f64; 2]; 3],
    pub flags: u32,
}

#[repr(C)]
pub struct Instance {
    pub nodes: [u32; NODES],
    pub collapsed: [bool; 1],
    pub states: [u32; 1],
    pub resist: [*mut f64; ENTRIES],
    pub react: [*mut f64; ENTRIES],
    pub slots: [Slot; SLOTS],
    pub given: [bool; SLOTS],
    pub kelvin: f64,
    pub results: Results,
}

#[repr(C)]
pub struct Model {
    pub slots: [Slot; SLOTS],
    pub given: [bool; SLOTS],
}

/// The part of a model that differs from one to the next.
pub trait Device: 'static {
    const NAME: &'static CStr;
    const TERMINALS: usize;
    const NODES: &'static Shared<&'static [Node]>;
    const ENTRIES: &'static [JacobianEntry];
    const COLLAPSIBLE: &'static [NodePair] = &[];
    const NOISE: &'static Shared<&'static [NoiseSource]> = &Shared { table: &[] };
    const NOISE_TYPES: &'static [u32] = &[];
    /// Instance parameters, model parameters and results.
    const PARAMETERS: &'static Shared<&'static [ParamOpvar]>;
    const COUNTS: [usize; 3];
    /// The default of each parameter.
    const DEFAULTS: &'static [f64];
    /// Values `$limit` keeps.
    const STATES: u32 = 0;

    /// Checks the parameters. The error is the number of one out of range.
    fn setup(_instance: &mut Instance) -> Result<(), u32> {
        Ok(())
    }

    fn eval(instance: &mut Instance, point: &Evaluation) -> Results;
}

/// What the simulator tells an evaluation.
pub struct Evaluation {
    handle: Data,
    info: SimInfo,
}

pub const NOTHING: Results = Results {
    f: [0.0; NODES],
    q: [0.0; NODES],
    lim_f: [0.0; NODES],
    lim_q: [0.0; NODES],
    g: [0.0; ENTRIES],
    c: [0.0; ENTRIES],
    noise: [[0.0; 2]; 3],
    flags: 0,
};

type Pnjlim = unsafe extern "C" fn(bool, *mut bool, f64, f64, f64, f64) -> f64;

#[unsafe(no_mangle)]
pub static OSDI_LIM_TABLE_LEN: u32 = 1;
#[unsafe(no_mangle)]
pub static OSDI_LIM_TABLE: Shared<UnsafeCell<[LimFunction; 1]>> = Shared {
    table: UnsafeCell::new([LimFunction {
        name: c"pnjlim".as_ptr(),
        num_args: 2,
        func_ptr: ptr::null_mut(),
    }]),
};
#[unsafe(no_mangle)]
#[allow(non_upper_case_globals, reason = "the interface gives this name")]
pub static osdi_log: Shared<UnsafeCell<Option<LogFn>>> = Shared { table: UnsafeCell::new(None) };

impl Evaluation {
    pub fn node(&self, instance: &Instance, index: usize) -> f64 {
        // SAFETY: the simulator gives numbers that lie inside its vector.
        unsafe { *self.info.prev_solve.add(instance.nodes[index] as usize) }
    }

    /// `$simparam(name)`, which must exist.
    pub fn simparam(&self, name: &CStr) -> f64 {
        let mut index = 0;
        loop {
            // SAFETY: the list ends with a null pointer.
            let known = unsafe { *self.info.paras.names.add(index) };
            assert!(!known.is_null(), "the simulator has no parameter {name:?}");
            // SAFETY: the names are C strings, each with one value.
            if unsafe { CStr::from_ptr(known) } == name {
                return unsafe { *self.info.paras.vals.add(index) };
            }
            index += 1;
        }
    }

    pub fn has(&self, flag: u32) -> bool {
        self.info.flags & flag != 0
    }

    /// `$limit(new, "pnjlim", scale, critical)`, and whether it changed `new`.
    pub fn limit(&self, instance: &Instance, new: f64, scale: f64, critical: f64) -> (f64, bool) {
        let state = instance.states[0] as usize;
        let mut value = new;
        let mut check = false;
        if self.has(ENABLE_LIM) {
            // SAFETY: the simulator filled in the function and the state.
            unsafe {
                let function = (*OSDI_LIM_TABLE.table.get())[0].func_ptr;
                let function: Pnjlim = std::mem::transmute(function);
                let old = *self.info.prev_state.add(state);
                value = function(self.has(INIT_LIM), &raw mut check, new, old, scale, critical);
            }
        }
        // SAFETY: as above.
        unsafe { *self.info.next_state.add(state) = value };
        (value, check)
    }

    /// `$display`.
    pub fn display(&self, text: &CStr, level: u32) {
        // SAFETY: the simulator set this before it created any instance.
        if let Some(log) = unsafe { *osdi_log.table.get() } {
            log(self.handle, text.as_ptr(), level);
        }
    }
}

/// Node or parameter names as the interface wants them.
pub const fn node(name: &'static CStr, is_flow: bool) -> Node {
    Node {
        name: name.as_ptr(),
        units: c"V".as_ptr(),
        residual_units: c"A".as_ptr(),
        resist_residual_off: 0,
        // ngspice integrates every charge whose place it knows; see `describe`.
        react_residual_off: NONE,
        resist_limit_rhs_off: NONE,
        react_limit_rhs_off: NONE,
        is_flow: is_flow as u8,
    }
}

pub const fn with_charge(mut node: Node, index: usize) -> Node {
    let results = std::mem::offset_of!(Instance, results);
    node.react_residual_off = (results + std::mem::offset_of!(Results, q) + 8 * index) as u32;
    node
}

pub const fn parameter(name: &'static [*const c_char; 1], flags: u32) -> ParamOpvar {
    let empty = c"".as_ptr();
    ParamOpvar {
        name: name.as_ptr(),
        num_alias: 0,
        description: empty,
        units: empty,
        flags,
        len: 0,
    }
}

pub const fn entry(row: u32, column: u32, index: usize) -> JacobianEntry {
    let react = std::mem::offset_of!(Instance, react) + index * size_of::<*mut f64>();
    let flags = 4 + 8;
    let nodes = NodePair { first: row, second: column };
    JacobianEntry { nodes, react_ptr_off: react as u32, flags }
}

pub const fn describe<D: Device>() -> Descriptor {
    let nodes = D::NODES.table;
    let [instance, model, results] = D::COUNTS;
    Descriptor {
        name: D::NAME.as_ptr(),
        num_nodes: nodes.len() as u32,
        num_terminals: D::TERMINALS as u32,
        nodes: nodes.as_ptr(),
        num_jacobian_entries: D::ENTRIES.len() as u32,
        jacobian_entries: D::ENTRIES.as_ptr(),
        num_collapsible: D::COLLAPSIBLE.len() as u32,
        collapsible: D::COLLAPSIBLE.as_ptr(),
        collapsed_offset: std::mem::offset_of!(Instance, collapsed) as u32,
        noise_sources: D::NOISE.table.as_ptr(),
        num_noise_src: D::NOISE.table.len() as u32,
        num_params: (instance + model) as u32,
        num_instance_params: instance as u32,
        num_opvars: results as u32,
        param_opvar: D::PARAMETERS.table.as_ptr(),
        node_mapping_offset: std::mem::offset_of!(Instance, nodes) as u32,
        jacobian_ptr_resist_offset: std::mem::offset_of!(Instance, resist) as u32,
        num_states: D::STATES,
        state_idx_off: std::mem::offset_of!(Instance, states) as u32,
        bound_step_offset: NONE,
        instance_size: size_of::<Instance>() as u32,
        model_size: size_of::<Model>() as u32,
        access: Some(access::<D>),
        setup_model: Some(setup_model),
        setup_instance: Some(setup_instance::<D>),
        eval: Some(eval::<D>),
        load_noise: Some(load_noise::<D>),
        load_residual_resist: Some(load_residual_resist::<D>),
        load_residual_react: Some(load_residual_react::<D>),
        load_limit_rhs_resist: None,
        load_limit_rhs_react: None,
        load_spice_rhs_dc: Some(load_spice_rhs_dc::<D>),
        load_spice_rhs_tran: Some(load_spice_rhs_tran::<D>),
        load_jacobian_resist: Some(load_jacobian_resist::<D>),
        load_jacobian_react: Some(load_jacobian_react::<D>),
        load_jacobian_tran: Some(load_jacobian_tran::<D>),
    }
}

pub const fn extend<D: Device>() -> Descriptor04 {
    Descriptor04 {
        base: describe::<D>(),
        given_flag_model: None,
        given_flag_instance: None,
        num_resistive_jacobian_entries: D::ENTRIES.len() as u32,
        num_reactive_jacobian_entries: D::ENTRIES.len() as u32,
        write_jacobian_array_resist: None,
        write_jacobian_array_react: None,
        num_inputs: 0,
        inputs: ptr::null(),
        load_jacobian_with_offset_resist: None,
        load_jacobian_with_offset_react: None,
        unknown_nature: ptr::null(),
        residual_nature: ptr::null(),
        noise_source_type: D::NOISE_TYPES.as_ptr(),
        load_noise_params: None,
    }
}

// SAFETY for all functions below: the simulator passes the data it allocated
// with the sizes in the descriptor, filled with zeros and then only changed by
// this library, and vectors that its own node numbers fit.

unsafe extern "C" fn access<D: Device>(
    instance: Data,
    model: Data,
    id: u32,
    flags: u32,
) -> *mut c_void {
    let id = id as usize;
    let of_instance = flags & ACCESS_INSTANCE != 0 || id >= D::COUNTS[0] + D::COUNTS[1];
    unsafe {
        let (slots, given) = if of_instance {
            let instance = instance.cast::<Instance>();
            (&raw mut (*instance).slots, &raw mut (*instance).given)
        } else {
            let model = model.cast::<Model>();
            (&raw mut (*model).slots, &raw mut (*model).given)
        };
        if flags & ACCESS_SET != 0 {
            (*given)[id] = true;
        }
        (&raw mut (*slots)[id]).cast()
    }
}

extern "C" fn setup_model(_: Data, _: Data, _: *mut SimParas, info: *mut InitInfo) {
    unsafe { *info = InitInfo { flags: 0, num_errors: 0, errors: ptr::null_mut() } };
}

unsafe extern "C" fn setup_instance<D: Device>(
    _: Data,
    instance: Data,
    model: Data,
    kelvin: f64,
    _: u32,
    _: *mut SimParas,
    info: *mut InitInfo,
) {
    let (instance, model) = unsafe { (&mut *instance.cast::<Instance>(), &*model.cast::<Model>()) };
    instance.kelvin = kelvin;
    for (id, default) in D::DEFAULTS.iter().enumerate() {
        if !instance.given[id] {
            instance.slots[id] = model.slots[id];
            if !model.given[id] {
                instance.slots[id].set(*default);
            }
        }
    }
    let mut result = InitInfo { flags: 0, num_errors: 0, errors: ptr::null_mut() };
    if let Err(parameter) = D::setup(instance) {
        let error = InitError { code: INIT_OUT_OF_BOUNDS, parameter };
        result.num_errors = 1;
        result.errors = Box::leak(Box::new(error));
    }
    unsafe { *info = result };
}

unsafe extern "C" fn eval<D: Device>(
    handle: Data,
    instance: Data,
    _: Data,
    info: *mut SimInfo,
) -> u32 {
    let instance = unsafe { &mut *instance.cast::<Instance>() };
    let point = Evaluation { handle, info: unsafe { *info } };
    instance.results = D::eval(instance, &point);
    // Compiled models calculate noise only when they are asked to.
    if point.info.flags & CALC_NOISE == 0 {
        instance.results.noise = NOTHING.noise;
    }
    instance.results.flags
}

unsafe extern "C" fn load_noise<D: Device>(instance: Data, _: Data, frequency: f64, out: *mut f64) {
    let instance = unsafe { &*instance.cast::<Instance>() };
    for (index, [density, exponent]) in
        instance.results.noise.iter().take(D::NOISE.table.len()).enumerate()
    {
        unsafe { *out.add(index) = density / frequency.powf(*exponent) };
    }
}

/// Adds one value for each node of the module.
unsafe fn add<D: Device>(instance: Data, out: *mut f64, value: impl Fn(&Results, usize) -> f64) {
    let instance = unsafe { &*instance.cast::<Instance>() };
    for index in 0..D::NODES.table.len() {
        unsafe { *out.add(instance.nodes[index] as usize) += value(&instance.results, index) };
    }
}

unsafe extern "C" fn load_residual_resist<D: Device>(instance: Data, _: Data, out: *mut f64) {
    unsafe { add::<D>(instance, out, |results, node| results.f[node]) };
}

unsafe extern "C" fn load_residual_react<D: Device>(instance: Data, _: Data, out: *mut f64) {
    unsafe { add::<D>(instance, out, |results, node| results.q[node]) };
}

unsafe extern "C" fn load_spice_rhs_dc<D: Device>(
    instance: Data,
    model: Data,
    out: *mut f64,
    x: *mut f64,
) {
    unsafe { load_spice_rhs_tran::<D>(instance, model, out, x, 0.0) };
}

/// `J x - f`, plus the corrections for limiting. The simulator adds the rate of
/// change of the charges itself.
unsafe extern "C" fn load_spice_rhs_tran<D: Device>(
    data: Data,
    _: Data,
    out: *mut f64,
    x: *mut f64,
    alpha: f64,
) {
    unsafe {
        add::<D>(data, out, |results, node| {
            results.lim_f[node] - results.f[node] + alpha * results.lim_q[node]
        });
    }
    let instance = unsafe { &*data.cast::<Instance>() };
    for (index, entry) in D::ENTRIES.iter().enumerate() {
        let [row, column] =
            [entry.nodes.first, entry.nodes.second].map(|node| instance.nodes[node as usize]);
        let slope = instance.results.g[index] + alpha * instance.results.c[index];
        unsafe { *out.add(row as usize) += slope * *x.add(column as usize) };
    }
}

unsafe extern "C" fn load_jacobian_resist<D: Device>(instance: Data, model: Data) {
    unsafe { load_jacobian_tran::<D>(instance, model, 0.0) };
}

unsafe extern "C" fn load_jacobian_react<D: Device>(instance: Data, _: Data, alpha: f64) {
    let instance = unsafe { &*instance.cast::<Instance>() };
    for index in 0..D::ENTRIES.len() {
        unsafe { *instance.react[index] += alpha * instance.results.c[index] };
    }
}

unsafe extern "C" fn load_jacobian_tran<D: Device>(instance: Data, _: Data, alpha: f64) {
    let instance = unsafe { &*instance.cast::<Instance>() };
    for index in 0..D::ENTRIES.len() {
        let slope = instance.results.g[index] + alpha * instance.results.c[index];
        unsafe { *instance.resist[index] += slope };
    }
}
