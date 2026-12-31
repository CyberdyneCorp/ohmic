//! Simulation options, with the defaults of ngspice.

/// How charges are integrated over time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Integration {
    /// Trapezoidal rule, order 2.
    #[default]
    Trapezoidal,
    /// Backward differentiation, order 2.
    Gear,
}

/// How MESFETs and MOS transistors of level 1 to 3 compute the charge on their gate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GateChargeModel {
    /// Meyer's capacitances, added up over time as in ngspice. A floating node
    /// may slowly gain or lose charge.
    #[default]
    Meyer,
    /// A charge that depends on the present voltages alone.
    Conserving,
}

/// Values set by `.options` and `.temp`. Temperatures are in kelvin.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// Relative tolerance.
    pub reltol: f64,
    /// Absolute current tolerance in amperes.
    pub abstol: f64,
    /// Absolute voltage tolerance in volts.
    pub vntol: f64,
    /// Absolute charge tolerance in coulombs.
    pub chgtol: f64,
    /// How far the truncation error estimate is relaxed.
    pub trtol: f64,
    /// Conductance across every junction, in siemens.
    pub gmin: f64,
    /// Iteration limit for the operating point.
    pub itl1: u32,
    /// Iteration limit for each point of a DC sweep.
    pub itl2: u32,
    /// Iteration limit for each time step.
    pub itl4: u32,
    /// Integration method.
    pub method: Integration,
    /// How much the trapezoidal rule relies on the last rate of change: 0.5 for its order 2, less
    /// to damp ringing, 0 for backward Euler.
    pub damping: f64,
    /// Highest integration order, 1 or 2.
    pub max_order: u32,
    /// Gate charge of MESFETs and of MOS transistors of level 1 to 3.
    pub gate_charge: GateChargeModel,
    /// Whether a transient analysis may leave out devices whose voltages hardly change; see
    /// [`DeviceModel::can_rest`](crate::DeviceModel::can_rest).
    pub bypass: bool,
    /// Whether an analysis of noise may follow. Without one a device may leave out nodes that only
    /// its noise needs; see [`DeviceModel::lacks_noise`](crate::DeviceModel::lacks_noise).
    pub with_noise: bool,
    /// Whether a transient analysis gives its results at even times instead of its own steps.
    pub even_times: bool,
    /// How long the `ic` of the code models `capacitoric` and `inductoric` rises from zero.
    pub ramp_time: f64,
    /// Circuit temperature.
    pub temperature: f64,
    /// Temperature at which model parameters were measured.
    pub nominal_temperature: f64,
}

impl Options {
    /// The highest order of integration. Backward differentiation of a higher one gives energy to
    /// an oscillation with little damping: a resonator at 1 V grew to 5e15 V with order 3, and
    /// every step passed the check of its error.
    pub const HIGHEST_ORDER: u32 = 2;
}

impl Default for Options {
    fn default() -> Self {
        Self {
            reltol: 1e-3,
            abstol: 1e-12,
            vntol: 1e-6,
            chgtol: 1e-14,
            trtol: 7.0,
            gmin: 1e-12,
            itl1: 100,
            itl2: 100,
            itl4: 100,
            method: Integration::Trapezoidal,
            damping: 0.5,
            max_order: 2,
            gate_charge: GateChargeModel::Meyer,
            bypass: true,
            with_noise: true,
            even_times: false,
            ramp_time: 0.0,
            temperature: 300.15,
            nominal_temperature: 300.15,
        }
    }
}
