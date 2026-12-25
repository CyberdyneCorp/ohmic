//! One module of a library, and the calls it takes.

use std::ffi::{CString, c_char, c_void};
use std::ptr;

use super::memory::Memory;
use crate::abi::{
    self, ACCESS_INSTANCE, ACCESS_READ, ACCESS_SET, Data, INIT_OUT_OF_BOUNDS, InitInfo,
    RETURN_FATAL, RETURN_FINISH, SimInfo, SimParas,
};

/// A node of a module: first the terminals, then the internal ones.
#[derive(Debug)]
pub(crate) struct NodeInfo {
    pub(crate) name: String,
    /// Whether the unknown is a branch current instead of a voltage.
    pub(crate) is_flow: bool,
}

/// A noise current between two nodes; `None` is ground.
#[derive(Debug)]
pub(crate) struct NoiseInfo {
    pub(crate) name: String,
    pub(crate) from: u32,
    pub(crate) to: Option<u32>,
    /// Whether the density is given as a table over frequency.
    pub(crate) is_table: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ValueKind {
    Real,
    Integer,
    Text,
}

/// A parameter or operating-point variable.
#[derive(Debug)]
pub(crate) struct Parameter {
    /// The name and its aliases.
    pub(crate) names: Vec<String>,
    pub(crate) kind: ValueKind,
    /// Length of an array, or 0 for a single value.
    pub(crate) length: usize,
}

/// A value for a parameter. A single number is a list of one.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Real(Vec<f64>),
    Integer(Vec<i32>),
    Text(CString),
}

/// Whose parameter to set.
pub(crate) enum Target<'a> {
    Instance(&'a mut Memory),
    Model(&'a mut Memory),
}

/// The functions of the library, all of which exist.
#[derive(Clone, Copy, Debug)]
pub(super) struct Functions {
    pub(super) access: abi::AccessFn,
    pub(super) setup_model: abi::SetupModelFn,
    pub(super) setup_instance: abi::SetupInstanceFn,
    pub(super) eval: abi::EvalFn,
    pub(super) noise: Option<abi::NoiseFn>,
    pub(super) residual_resist: abi::LoadVectorFn,
    pub(super) residual_react: abi::LoadVectorFn,
    pub(super) rhs_dc: abi::LoadRhsFn,
    pub(super) rhs_tran: abi::LoadRhsTranFn,
    pub(super) jacobian_resist: abi::LoadMatrixFn,
    pub(super) jacobian_react: abi::LoadScaledMatrixFn,
}

/// Places inside the data of an instance, checked against its size.
#[derive(Debug)]
pub(super) struct Offsets {
    pub(super) instance_size: usize,
    pub(super) model_size: usize,
    pub(super) nodes: usize,
    pub(super) states: usize,
    pub(super) collapsed: usize,
    pub(super) resist: usize,
    pub(super) react: Vec<Option<usize>>,
}

/// A module, with its description copied out of the library.
#[derive(Debug)]
pub(crate) struct Module {
    pub(crate) name: String,
    pub(crate) nodes: Vec<NodeInfo>,
    pub(crate) terminals: usize,
    /// Equation and unknown of each derivative.
    pub(crate) entries: Vec<(u32, u32)>,
    /// Nodes that may become one, depending on parameters. `None` is ground.
    pub(crate) collapsible: Vec<(u32, Option<u32>)>,
    pub(crate) noise: Vec<NoiseInfo>,
    /// Instance parameters, model parameters, then operating-point variables.
    pub(crate) parameters: Vec<Parameter>,
    /// How many of them can be set.
    pub(crate) settable: usize,
    /// How many of them belong to an instance.
    pub(crate) instance_parameters: usize,
    /// How many values `$limit` keeps between iterations.
    pub(crate) states: usize,
    /// Whether the module uses `$bound_step`.
    pub(crate) has_step_bound: bool,
    pub(super) functions: Functions,
    pub(super) offsets: Offsets,
}

/// What `$simparam` returns, in the order of [`SIMPARAM_NAMES`].
pub(crate) type SimValues = [f64; 10];

/// The names that ngspice offers too.
const SIMPARAM_NAMES: [&std::ffi::CStr; 10] = [
    c"iniLim",
    c"gmin",
    c"gdev",
    c"tnom",
    c"simulatorVersion",
    c"sourceScaleFactor",
    c"epsmin",
    c"reltol",
    c"vntol",
    c"abstol",
];

/// Storage for a [`SimParas`].
struct ParaTable {
    names: [*const c_char; 11],
    values: SimValues,
    nothing: [*const c_char; 1],
}

impl ParaTable {
    fn new(values: &SimValues) -> Self {
        let mut names = [ptr::null(); 11];
        for (slot, name) in names.iter_mut().zip(SIMPARAM_NAMES) {
            *slot = name.as_ptr();
        }
        Self { names, values: *values, nothing: [ptr::null()] }
    }

    /// Pointers into this table, valid while it is neither moved nor dropped.
    fn paras(&mut self) -> SimParas {
        SimParas {
            names: self.names.as_mut_ptr(),
            vals: self.values.as_mut_ptr(),
            names_str: self.nothing.as_mut_ptr(),
            vals_str: self.nothing.as_mut_ptr(),
        }
    }
}

/// Where a module is evaluated.
#[derive(Debug)]
pub(crate) struct Point<'a> {
    /// Every unknown of the circuit.
    pub(crate) x: &'a [f64],
    /// State of the previous iteration.
    pub(crate) state: &'a [f64],
    /// State for the next one.
    pub(crate) next_state: &'a mut [f64],
    pub(crate) time: f64,
    pub(crate) simparams: &'a SimValues,
    /// What to calculate, and for which analysis.
    pub(crate) flags: u32,
}

/// The derivatives of one instance, in the order of [`Module::entries`].
#[derive(Clone, Debug, Default)]
pub(crate) struct Matrix {
    pub(crate) resist: Vec<f64>,
    pub(crate) react: Vec<f64>,
}

/// The handle through which messages find out who sent them.
fn handle(caller: &String) -> Data {
    ptr::from_ref(caller).cast_mut().cast()
}

impl Module {
    /// Data for a new instance.
    pub(crate) fn instance(&self) -> Memory {
        Memory::new(self.offsets.instance_size)
    }

    /// Data for a new model.
    pub(crate) fn model(&self) -> Memory {
        Memory::new(self.offsets.model_size)
    }

    /// Sets parameter `id` to a value whose type and length fit.
    pub(crate) fn set(&self, target: Target<'_>, id: usize, value: &Value) -> Result<(), String> {
        let parameter = &self.parameters[id];
        let (kind, length) = match value {
            Value::Real(values) => (ValueKind::Real, values.len()),
            Value::Integer(values) => (ValueKind::Integer, values.len()),
            Value::Text(_) => (ValueKind::Text, 1),
        };
        assert!(kind == parameter.kind && length == parameter.length.max(1));
        let (memory, instance, model, flags) = match target {
            Target::Instance(memory) => {
                let address = memory.address();
                (memory, address, ptr::null_mut(), ACCESS_SET | ACCESS_INSTANCE)
            }
            Target::Model(memory) => {
                let address = memory.address();
                (memory, ptr::null_mut(), address, ACCESS_SET)
            }
        };
        // SAFETY: the data belongs to this module, and `id` is one of its
        // parameters. For a parameter of a model the instance may be null, and
        // for one of an instance the model may be.
        let place = unsafe { (self.functions.access)(instance, model, id as u32, flags) };
        if place.is_null() {
            return Err("the model does not let it be set".to_owned());
        }
        // SAFETY: `place` has room for the type and length of this parameter,
        // which are those of the value. The text lives as long as the data.
        unsafe {
            match value {
                Value::Real(values) => copy(values, place),
                Value::Integer(values) => copy(values, place),
                Value::Text(text) => copy(&[memory.keep(text)], place),
            }
        }
        Ok(())
    }

    /// Reads a parameter or variable, if it is a single number.
    pub(crate) fn number(
        &self,
        instance: &mut Memory,
        model: &mut Memory,
        id: usize,
    ) -> Option<f64> {
        let Parameter { kind, length: 0, .. } = self.parameters[id] else { return None };
        let of_instance = if id < self.instance_parameters { ACCESS_INSTANCE } else { 0 };
        let flags = ACCESS_READ | of_instance;
        // SAFETY: the data belongs to this module and `id` is in its table.
        let place = unsafe {
            (self.functions.access)(instance.address(), model.address(), id as u32, flags)
        };
        if place.is_null() {
            return None;
        }
        match kind {
            // SAFETY: the library returned the place of a value of this type.
            ValueKind::Real => Some(unsafe { place.cast::<f64>().read_unaligned() }),
            // SAFETY: as above.
            ValueKind::Integer => Some(f64::from(unsafe { place.cast::<i32>().read_unaligned() })),
            ValueKind::Text => None,
        }
    }

    /// Fills in defaults and checks the parameters of a model.
    pub(crate) fn setup_model(
        &self,
        caller: &String,
        model: &mut Memory,
        simparams: &SimValues,
    ) -> Result<(), String> {
        let mut table = ParaTable::new(simparams);
        let mut paras = table.paras();
        let mut info = InitInfo { flags: 0, num_errors: 0, errors: ptr::null_mut() };
        // SAFETY: the data belongs to this module; everything else lives
        // until the end of this function, longer than the call.
        unsafe {
            (self.functions.setup_model)(
                handle(caller),
                model.address(),
                &raw mut paras,
                &raw mut info,
            );
        }
        self.setup_result(&info)
    }

    /// Prepares an instance for a temperature in kelvin, and decides which
    /// nodes collapse.
    pub(crate) fn setup_instance(
        &self,
        caller: &String,
        (instance, model): (&mut Memory, &mut Memory),
        temperature: f64,
        connected: usize,
        simparams: &SimValues,
    ) -> Result<(), String> {
        for index in 0..self.collapsible.len() {
            // The library only ever sets these flags.
            instance.write(self.offsets.collapsed + index, 0_u8);
        }
        let mut table = ParaTable::new(simparams);
        let mut paras = table.paras();
        let mut info = InitInfo { flags: 0, num_errors: 0, errors: ptr::null_mut() };
        // SAFETY: as in `setup_model`; the model has been set up before.
        unsafe {
            (self.functions.setup_instance)(
                handle(caller),
                instance.address(),
                model.address(),
                temperature,
                connected as u32,
                &raw mut paras,
                &raw mut info,
            );
        }
        self.setup_result(&info)
    }

    fn setup_result(&self, info: &InitInfo) -> Result<(), String> {
        if info.flags & (RETURN_FATAL | RETURN_FINISH) != 0 {
            return Err("the model stopped with `$fatal` or `$finish`".to_owned());
        }
        if info.num_errors == 0 || info.errors.is_null() {
            return Ok(());
        }
        // SAFETY: the library returns this many errors. They were allocated by
        // its own C library and are left to it, since this happens once.
        let errors = unsafe { std::slice::from_raw_parts(info.errors, info.num_errors as usize) };
        let describe = |error: &abi::InitError| match self.parameters.get(error.parameter as usize)
        {
            Some(parameter) if error.code == INIT_OUT_OF_BOUNDS => {
                format!("`{}` is outside its range", parameter.names[0])
            }
            _ => format!("the model reports error {}", error.code),
        };
        Err(errors.iter().map(describe).collect::<Vec<_>>().join("; "))
    }

    /// Which pairs of [`Module::collapsible`] the last setup made one node.
    pub(crate) fn collapsed(&self, instance: &Memory) -> Vec<bool> {
        let flag = |index| instance.read::<u8>(self.offsets.collapsed + index) != 0;
        (0..self.collapsible.len()).map(flag).collect()
    }

    /// Tells an instance the numbers of its nodes and states in the circuit.
    pub(crate) fn number_nodes(&self, instance: &mut Memory, nodes: &[u32], states: &[u32]) {
        assert!(nodes.len() == self.nodes.len() && states.len() == self.states);
        let past = |numbers: &[u32]| numbers.iter().max().map_or(0, |last| *last as usize + 1);
        instance.reach = (past(nodes), past(states));
        for (index, node) in nodes.iter().enumerate() {
            instance.write(self.offsets.nodes + 4 * index, *node);
        }
        for (index, state) in states.iter().enumerate() {
            instance.write(self.offsets.states + 4 * index, *state);
        }
    }

    /// Evaluates an instance and returns the `RETURN_` flags. The results stay
    /// in the instance, where the functions below collect them.
    ///
    /// Panics, as those functions do, when a vector is too short for the
    /// numbers given to [`number_nodes`](Self::number_nodes).
    pub(crate) fn evaluate(
        &self,
        caller: &String,
        (instance, model): (&mut Memory, &mut Memory),
        point: Point<'_>,
    ) -> u32 {
        let (unknowns, states) = instance.reach;
        assert!(point.x.len() >= unknowns && point.state.len() >= states);
        assert!(point.next_state.len() >= states);
        let mut table = ParaTable::new(point.simparams);
        let mut info = SimInfo {
            paras: table.paras(),
            abstime: point.time,
            prev_solve: point.x.as_ptr().cast_mut(),
            prev_state: point.state.as_ptr().cast_mut(),
            next_state: point.next_state.as_mut_ptr(),
            flags: point.flags,
        };
        // SAFETY: the data belongs to this module and has been set up. The
        // library indexes the vectors by the numbers in the instance, which were
        // just checked against their lengths, and only reads the solution and the old state.
        unsafe {
            (self.functions.eval)(
                handle(caller),
                instance.address(),
                model.address(),
                &raw mut info,
            )
        }
    }

    /// Adds the static currents to a vector over all unknowns.
    pub(crate) fn currents(&self, (instance, model): (&mut Memory, &mut Memory), out: &mut [f64]) {
        assert!(out.len() >= instance.reach.0);
        // SAFETY: the instance has been evaluated, and its node numbers lie
        // inside the vector.
        unsafe {
            (self.functions.residual_resist)(instance.address(), model.address(), out.as_mut_ptr());
        }
    }

    /// Adds the charges to a vector over all unknowns.
    pub(crate) fn charges(&self, (instance, model): (&mut Memory, &mut Memory), out: &mut [f64]) {
        assert!(out.len() >= instance.reach.0);
        // SAFETY: as in `currents`.
        unsafe {
            (self.functions.residual_react)(instance.address(), model.address(), out.as_mut_ptr());
        }
    }

    /// Adds the right-hand side that a SPICE matrix equation would have, with
    /// charges multiplied by `rate`, if there is one, and left out otherwise.
    pub(crate) fn right_hand_side(
        &self,
        (instance, model): (&mut Memory, &mut Memory),
        x: &[f64],
        rate: Option<f64>,
        rhs: &mut [f64],
    ) {
        assert!(rhs.len().min(x.len()) >= instance.reach.0);
        let (instance, model) = (instance.address(), model.address());
        let (rhs, x) = (rhs.as_mut_ptr(), x.as_ptr().cast_mut());
        // SAFETY: as in `currents`; the solution is only read.
        unsafe {
            match rate {
                Some(rate) => (self.functions.rhs_tran)(instance, model, rhs, x, rate),
                None => (self.functions.rhs_dc)(instance, model, rhs, x),
            }
        }
    }

    /// Collects the derivatives of an instance.
    pub(crate) fn derivatives(
        &self,
        (instance, model): (&mut Memory, &mut Memory),
        matrix: &mut Matrix,
    ) {
        for part in [&mut matrix.resist, &mut matrix.react] {
            part.clear();
            part.resize(self.entries.len(), 0.0);
        }
        // The library adds through pointers that it finds in the instance.
        let (resist, react) = (matrix.resist.as_mut_ptr(), matrix.react.as_mut_ptr());
        for (index, offset) in self.offsets.react.iter().enumerate() {
            let place = self.offsets.resist + index * size_of::<*mut f64>();
            instance.write(place, resist.wrapping_add(index));
            if let Some(offset) = offset {
                instance.write(*offset, react.wrapping_add(index));
            }
        }
        let (instance, model) = (instance.address(), model.address());
        // SAFETY: the instance has been evaluated, and all its pointers were
        // just set to elements of vectors that live longer than the calls.
        unsafe {
            (self.functions.jacobian_resist)(instance, model);
            (self.functions.jacobian_react)(instance, model, 1.0);
        }
    }

    /// The power density of each noise source, in A²/Hz.
    pub(crate) fn noise_densities(
        &self,
        (instance, model): (&mut Memory, &mut Memory),
        frequency: f64,
    ) -> Vec<f64> {
        let mut densities = vec![0.0; self.noise.len()];
        if let Some(noise) = self.functions.noise {
            // SAFETY: the instance has been evaluated with noise, and the
            // vector has one element for each source.
            unsafe {
                noise(instance.address(), model.address(), frequency, densities.as_mut_ptr());
            }
        }
        densities
    }
}

/// Copies values to a place in the data of a library.
///
/// # Safety
///
/// `place` must have room for all of them.
unsafe fn copy<T: Copy>(values: &[T], place: *mut c_void) {
    // SAFETY: the caller promises the room. As bytes, any alignment is fine,
    // and the values cannot overlap with memory that only the library knows.
    unsafe {
        ptr::copy_nonoverlapping(
            values.as_ptr().cast::<u8>(),
            place.cast::<u8>(),
            size_of_val(values),
        );
    }
}
