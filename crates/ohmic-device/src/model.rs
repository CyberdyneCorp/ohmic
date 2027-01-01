//! What a device implements and what the engine stores.

use std::collections::HashMap;
use std::sync::Arc;

use num_complex::Complex64;
use ohmic_base::{MatrixSlot, SimResult, StateSlot, Unknown};

use crate::{ChargeSlot, Options, Recall, Record, Remark};

/// Everything a device may read during an evaluation.
#[derive(Clone, Copy, Debug)]
pub struct EvalContext<'a> {
    /// The present guess for every unknown, ground included.
    pub x: &'a [f64],
    /// Device state written in the previous iteration.
    pub state: &'a [f64],
    /// Device state at the last accepted time point, while a transient
    /// analysis solves for the next one. For charges that depend on the path.
    pub accepted: Option<&'a [f64]>,
    /// Time in seconds; zero outside transient analysis.
    pub time: f64,
    /// The time that the signal of a modulated source follows, while its carrier follows
    /// `time`. Nothing means that both are the same, as everywhere but in an analysis of envelopes.
    pub slow_time: Option<f64>,
    /// Whether sources follow their waveform instead of their DC value.
    pub transient: bool,
    /// Whether there is no previous iteration: use a junction starting guess
    /// in place of `x`, and do not read `state`.
    pub first_iteration: bool,
    /// Whether a transient analysis with `uic` is collecting its starting
    /// charges. A device with an `ic` parameter evaluates at that value, any
    /// other at `x`, and neither limits nor corrects back to `x`.
    pub from_initial_conditions: bool,
    /// Whether the derivatives are for AC or noise analysis, where a resistor
    /// may have a different value.
    pub small_signal: bool,
    /// Whether nobody will read the charges and their derivatives, because
    /// they do not change. A device may then leave them out.
    pub at_rest: bool,
    /// Conductance to place across every junction.
    pub gmin: f64,
    /// Factor on every independent source, below 1 while sources are ramped up.
    pub source_scale: f64,
    /// Values that the event side sets, by [`DriveSlot`](ohmic_base::DriveSlot).
    /// Without any, a device that waits for them is at rest: harmonic balance
    /// adds what it does over frequency from its dispersion.
    pub drives: &'a [f64],
}

impl<'a> EvalContext<'a> {
    /// For reading quantities at a finished solution `x`, at `time` in a
    /// transient analysis. Quantities depend on neither `state` nor `drives`,
    /// which only need the right lengths.
    #[must_use]
    pub fn of_result(
        x: &'a [f64],
        state: &'a [f64],
        drives: &'a [f64],
        time: Option<f64>,
        options: &Options,
    ) -> Self {
        Self {
            x,
            state,
            accepted: None,
            drives,
            time: time.unwrap_or_default(),
            slow_time: None,
            transient: time.is_some(),
            first_iteration: false,
            from_initial_conditions: false,
            at_rest: false,
            small_signal: false,
            gmin: options.gmin,
            source_scale: 1.0,
        }
    }
}

impl EvalContext<'_> {
    /// The present value of `unknown`.
    #[must_use]
    pub fn at(&self, unknown: Unknown) -> f64 {
        self.x[unknown.index()]
    }

    /// The voltage from `a` to `b`.
    #[must_use]
    pub fn across(&self, a: Unknown, b: Unknown) -> f64 {
        self.at(a) - self.at(b)
    }
}

/// Where a device adds its contribution. Every array starts at zero except
/// `next_state`, which starts as a copy of [`EvalContext::state`].
#[derive(Debug)]
pub struct Stamps<'a> {
    /// Static currents and branch equations, by unknown.
    pub f: &'a mut [f64],
    /// Charges and fluxes, by unknown.
    pub q: &'a mut [f64],
    /// Derivatives of `f`, by matrix slot.
    pub g: &'a mut [f64],
    /// Derivatives of `q`, by matrix slot.
    pub c: &'a mut [f64],
    /// Charges reported one by one, by [`ChargeSlot`].
    pub charges: &'a mut [f64],
    /// Their derivatives, in the order of the controls of each charge.
    pub charge_slopes: &'a mut [f64],
    /// State for the next iteration.
    pub next_state: &'a mut [f64],
    /// Set when a device evaluated itself away from `x` to help convergence.
    /// Newton iteration may not stop while this is set.
    pub limited: bool,
    /// Where `f`, `g` and `c` are also added up with more digits, if anyone asks.
    pub details: Option<Details<'a>>,
}

/// Sums with all their digits.
///
/// A resistor of 1 milliohm beside a leakage of 1 pS leaves one digit of the
/// leakage in their sum, but only the leakage decides the voltage. The same is
/// true of a current of 1 kA beside one of 1 pA.
#[derive(Debug)]
pub struct Details<'a> {
    /// Static currents and branch equations, by unknown.
    pub f: &'a mut [Detail],
    /// The derivatives of `f`, by matrix slot.
    pub g: &'a mut [Detail],
    /// The derivatives of `q`, by matrix slot.
    pub c: &'a mut [Detail],
}

/// One sum with all its digits.
#[derive(Clone, Copy, Debug, Default)]
pub struct Detail {
    /// The rounded sum.
    pub sum: f64,
    /// What rounding took from it.
    pub lost: f64,
    /// What a small relative change of every term changes in the sum, in units
    /// of that change. Terms of the same magnitude change alike, because they
    /// come from one device value: the four entries of a conductance still
    /// cancel each other.
    pub change: f64,
}

impl Detail {
    /// Adds a term.
    #[cold]
    pub fn add(&mut self, value: f64) {
        // Exact for any two numbers: D. E. Knuth, TAOCP 2, 4.2.2.
        let sum = self.sum + value;
        let added = sum - self.sum;
        self.lost += (self.sum - (sum - added)) + (value - added);
        self.sum = sum;
        self.change += value * scatter(value.abs().to_bits());
    }
}

/// A number between -1 and 1 that follows from `seed` without any pattern: the
/// output function of SplitMix64 (G. L. Steele, D. Lea and C. H. Flood, OOPSLA
/// 2014).
#[must_use]
pub fn scatter(seed: u64) -> f64 {
    let mut bits = seed;
    bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    bits ^= bits >> 31;
    (bits >> 11) as f64 / (1_u64 << 52) as f64 - 1.0
}

impl Stamps<'_> {
    /// Adds to the static part of equation `row`.
    pub fn add_f(&mut self, row: Unknown, value: f64) {
        self.f[row.index()] += value;
        if let Some(details) = &mut self.details {
            details.f[row.index()].add(value);
        }
    }

    /// Adds to the charge part of equation `row`.
    pub fn add_q(&mut self, row: Unknown, value: f64) {
        self.q[row.index()] += value;
    }

    /// Adds to a derivative of `f`.
    pub fn add_g(&mut self, slot: MatrixSlot, value: f64) {
        self.g[slot.index()] += value;
        if let Some(details) = &mut self.details {
            details.g[slot.index()].add(value);
        }
    }

    /// Adds to a derivative of `q`.
    pub fn add_c(&mut self, slot: MatrixSlot, value: f64) {
        self.c[slot.index()] += value;
        if let Some(details) = &mut self.details {
            details.c[slot.index()].add(value);
        }
    }

    /// Reports a stored charge and its derivatives. This is in addition to the
    /// contributions to `q` and `c`, not in place of them.
    pub fn store(&mut self, slot: ChargeSlot, value: f64, slopes: &[f64]) {
        self.charges[slot.charge as usize] = value;
        let first = slot.slope as usize;
        self.charge_slopes[first..first + slopes.len()].copy_from_slice(slopes);
    }

    /// Saves a state value for the next iteration.
    pub fn save(&mut self, slot: StateSlot, value: f64) {
        self.next_state[slot.index()] = value;
    }
}

/// One physical noise generator: a current between two nodes with power
/// density `white + flicker / frequency^exponent`, in A²/Hz.
///
/// Flicker noise is a slow change of a conductance, so that it turns with the
/// current through it: `from` is the end that this current enters at present.
#[derive(Clone, Debug, PartialEq)]
pub struct NoiseSource {
    /// The element and mechanism, such as `q1.shot_base`.
    pub name: String,
    /// The node the noise current leaves.
    pub from: Unknown,
    /// The node the noise current enters.
    pub to: Unknown,
    /// Density that does not depend on frequency.
    pub white: f64,
    /// Flicker density at 1 Hz.
    pub flicker: f64,
    /// Exponent of the flicker term.
    pub exponent: f64,
    /// A second current that the fluctuation behind `white` causes elsewhere.
    /// Such a source has no flicker noise.
    pub induced: Option<InducedNoise>,
}

/// A current that a white noise source induces through a capacitance, such as
/// that from the channel of a transistor into its gate. It leads the current of
/// the source by a quarter of a period, and its density is
/// `white x² / (1 + x²)` with `x = 2 pi frequency delay`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InducedNoise {
    /// The node the current leaves.
    pub from: Unknown,
    /// The node the current enters.
    pub to: Unknown,
    /// Another node that a part of the current leaves instead, and that part.
    pub beside: Option<(Unknown, f64)>,
    /// Density at high frequencies in A²/Hz.
    pub white: f64,
    /// Time constant in seconds.
    pub delay: f64,
}

impl InducedNoise {
    /// The ways of the current, from one node to another, and the share of each.
    #[must_use]
    pub fn paths(&self) -> [([Unknown; 2], f64); 2] {
        let (other, share) = self.beside.unwrap_or((self.from, 0.0));
        [([self.from, self.to], 1.0 - share), ([other, self.to], share)]
    }
}

/// A parameter that `.sens` can differentiate by.
#[derive(Clone, Debug, PartialEq)]
pub struct Tunable {
    /// The name [`DeviceModel::set_parameter`] knows it by. A leading colon
    /// marks a parameter of the model card, changed for this instance only.
    pub name: String,
    /// The present value.
    pub value: f64,
    /// Whether this is the value of the element, such as ohms for a resistor.
    pub principal: bool,
    /// Whether it can change nothing at DC.
    pub reactive: bool,
}

impl Tunable {
    /// An ordinary parameter.
    #[must_use]
    pub fn new(name: impl Into<String>, value: f64) -> Self {
        Self { name: name.into(), value, principal: false, reactive: false }
    }

    /// Marks the value of the element.
    #[must_use]
    pub fn principal(self) -> Self {
        Self { principal: true, ..self }
    }

    /// Marks a parameter without effect at DC.
    #[must_use]
    pub fn reactive(self) -> Self {
        Self { reactive: true, ..self }
    }
}

/// A port of the circuit for `.sp`: a voltage source with an impedance.
#[derive(Clone, Debug, PartialEq)]
pub struct Port {
    /// The name of the source.
    pub name: String,
    /// Position among the ports, from 1.
    pub number: u32,
    /// Reference impedance in ohms.
    pub impedance: f64,
    /// The current of the source. Its equation is
    /// `v(first) - v(second) - impedance * i - E = 0`.
    pub branch: Unknown,
}

/// What the author of a device writes: one instance, statically dispatched.
pub trait DeviceModel: Send + Sync + Clone + 'static {
    /// The element name, with its subcircuit path.
    fn name(&self) -> &str;

    /// Recomputes everything that depends on temperature. The circuit
    /// compiler calls it before the first evaluation.
    fn set_temperature(&mut self, _options: &Options) -> SimResult<()> {
        Ok(())
    }

    /// Adds `f`, `q` and their derivatives.
    ///
    /// A device that evaluates at a limited voltage `v*` instead of `v` adds
    /// the first-order correction, so that `f` and `q` stay linearised about
    /// `v*` and are expressed at `v`, and sets [`Stamps::limited`].
    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>);

    /// Whether `f` and `q` are linear in the unknowns for every context, and
    /// need no state. One Newton iteration then solves a circuit of such
    /// devices exactly.
    fn is_linear(&self) -> bool {
        false
    }

    /// Whether the device has steep curves and evaluates them at any voltage, without a
    /// limit of its own. The engine then takes smaller steps on the way to a solution.
    fn is_unlimited(&self) -> bool {
        false
    }

    /// Whether, besides being linear, `f` and `q` are zero when all unknowns
    /// are, and never depend on time. This is so for anything but a source,
    /// and lets a transient analysis evaluate the device only once.
    fn is_proportional(&self) -> bool {
        false
    }

    /// Whether an evaluation takes a microsecond or more. The engine then evaluates many such
    /// devices on several threads, by [`record`](Self::record). All instances of a type must agree.
    fn is_slow(&self) -> bool {
        false
    }

    /// Does the same as [`eval`](Self::eval), but writes everything down in place of adding it.
    /// Only for [slow](Self::is_slow) devices. Both are one function with a [`Sink`](crate::Sink).
    fn record(&self, _cx: &EvalContext<'_>, _record: &mut Record) {}

    /// Whether nothing but [`EvalContext::gmin`], what kind of analysis it is, and the unknowns
    /// that the device has derivatives by decides what [`eval`](Self::eval) adds. In a
    /// transient analysis the engine then continues the last evaluation of a slow device to
    /// first order while these unknowns hardly change.
    fn can_rest(&self) -> bool {
        false
    }

    /// Every matrix slot of the device, if equations may depend on unknowns
    /// that it does not connect them with, as in a controlled source. Whether
    /// such a device holds a voltage is found from its own derivatives. Others
    /// return nothing. All instances of a type must agree.
    fn controlled_slots(&self) -> Vec<MatrixSlot> {
        Vec::new()
    }

    /// Adds small-signal excitation to the right-hand side of `A x = rhs`.
    fn ac_excitation(&self, _rhs: &mut [Complex64]) {}

    /// The same for one of the two tones of `.disto`, counted from 0.
    fn distortion_excitation(&self, _tone: usize, _rhs: &mut [Complex64]) {}

    /// Whether the device was built without [`Options::with_noise`] and has left something out, so
    /// that [`noise`](Self::noise) would not list everything.
    fn lacks_noise(&self) -> bool {
        false
    }

    /// Lists noise generators at the operating point in `cx`.
    fn noise(&self, _cx: &EvalContext<'_>, _out: &mut Vec<NoiseSource>) {}

    /// Lists noise generators whose density follows no power law. `white` is
    /// then the density at this frequency alone. How many there are must not
    /// depend on the frequency.
    fn noise_at(&self, _cx: &EvalContext<'_>, _frequency: f64, _out: &mut Vec<NoiseSource>) {}

    /// For small signals of the angular frequency `omega`: what a device with
    /// a delay or a spread-out part adds to its entries of `G + j omega C` at
    /// the operating point in `cx`. At `omega = 0` this is nothing.
    fn dispersion(
        &self,
        _cx: &EvalContext<'_>,
        _omega: f64,
        _out: &mut Vec<(MatrixSlot, Complex64)>,
    ) {
    }

    /// Whether [`dispersion`](Self::dispersion) adds anything, so that the
    /// equations are no polynomials of the frequency.
    fn is_dispersive(&self, _cx: &EvalContext<'_>) -> bool {
        false
    }

    /// Whether the device is only described by its response to each frequency, so
    /// that analyses in time, and those of nonlinear small signals, cannot use it.
    fn needs_frequency(&self) -> bool {
        false
    }

    /// The first time strictly after `time` at which a waveform has a corner.
    fn next_breakpoint(&self, _time: f64) -> Option<f64> {
        None
    }

    /// Sets an instance parameter by lower-case name, for sweeps and `alter`.
    /// Returns false when there is no such parameter.
    fn set_parameter(&mut self, _name: &str, _value: f64) -> SimResult<bool> {
        Ok(false)
    }

    /// Lets a source written with `external` follow these times and values. Returns false for
    /// every other device.
    fn drive(&mut self, _points: &Arc<[(f64, f64)]>) -> bool {
        false
    }

    /// The parameters that `.sens` differentiates by, with their values.
    fn tunables(&self) -> Vec<Tunable> {
        Vec::new()
    }

    /// The port this device is, if it is one.
    fn port(&self) -> Option<Port> {
        None
    }

    /// The branch current of a voltage source that has an `ac` value, even if
    /// that is zero. `.pz` takes such sources out of the circuit.
    fn signal_branch(&self) -> Option<Unknown> {
        None
    }

    /// The node whose voltage is the temperature of the device, if its own power
    /// raises that, with the temperature it has without power. The search for
    /// an operating point holds it there until the rest is solved.
    fn junction(&self) -> Option<(Unknown, f64)> {
        None
    }

    /// Reads a parameter or operating-point value such as `gm` or `id`.
    fn query(&self, _name: &str, _cx: &EvalContext<'_>) -> Option<f64> {
        None
    }
}

/// All instances of one model. The engine makes one virtual call per batch.
pub trait DeviceBatch: Send + Sync {
    /// See [`DeviceModel::set_temperature`].
    fn set_temperature(&mut self, options: &Options) -> SimResult<()>;
    /// See [`DeviceModel::eval`].
    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>);
    /// Whether every device is linear; see [`DeviceModel::is_linear`].
    fn is_linear(&self) -> bool {
        false
    }
    /// Whether this holds for every device; see [`DeviceModel::is_proportional`].
    fn is_proportional(&self) -> bool {
        false
    }
    /// Whether this holds for some device; see [`DeviceModel::is_unlimited`].
    fn is_unlimited(&self) -> bool {
        false
    }
    /// The number of devices, if they are [slow](DeviceModel::is_slow), or else 0.
    fn slow_devices(&self) -> usize {
        0
    }
    /// Writes down what one of the [`slow_devices`](Self::slow_devices) adds, counted from 0.
    fn record(&self, _index: usize, _cx: &EvalContext<'_>, _record: &mut Record) {}
    /// How many of the slow devices [`record_some`](Self::record_some) should get at a time. More
    /// than one if it evaluates them side by side.
    fn at_once(&self) -> usize {
        1
    }
    /// Does the same as [`record`](Self::record) for several devices, each with its record. What a
    /// device adds must not depend on the others. Their positions are in ascending order.
    fn record_some(&self, devices: &mut [(usize, &mut Record)], cx: &EvalContext<'_>) {
        devices.iter_mut().for_each(|(index, record)| self.record(*index, cx, record));
    }
    /// Whether this holds for every device; see [`DeviceModel::can_rest`].
    fn can_rest(&self) -> bool {
        false
    }
    /// Evaluates devices with [`DeviceModel::controlled_slots`] one after the
    /// other. After each one, `take` gets these slots and has to set them back
    /// to zero. Returns false when the batch has no such devices.
    fn eval_controlled(
        &self,
        _cx: &EvalContext<'_>,
        _out: &mut Stamps<'_>,
        _take: &mut dyn FnMut(Vec<MatrixSlot>, &mut Stamps<'_>),
    ) -> bool {
        false
    }
    /// What the devices remember during an analysis, if they do. Each analysis asks for its
    /// own.
    fn recall(&self) -> Option<Box<dyn Recall>> {
        None
    }
    /// See [`DeviceModel::ac_excitation`].
    fn ac_excitation(&self, rhs: &mut [Complex64]);
    /// The name of the first device that [lacks noise](DeviceModel::lacks_noise).
    fn lacks_noise(&self) -> Option<&str> {
        None
    }
    /// See [`DeviceModel::noise`].
    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>);
    /// See [`DeviceModel::noise_at`].
    fn noise_at(&self, _cx: &EvalContext<'_>, _frequency: f64, _out: &mut Vec<NoiseSource>) {}
    /// See [`DeviceModel::dispersion`].
    fn dispersion(
        &self,
        _cx: &EvalContext<'_>,
        _omega: f64,
        _out: &mut Vec<(MatrixSlot, Complex64)>,
    ) {
    }
    /// The name of the first device that [is dispersive](DeviceModel::is_dispersive).
    fn dispersive(&self, _cx: &EvalContext<'_>) -> Option<&str> {
        None
    }
    /// The name of the first device that [needs a frequency](DeviceModel::needs_frequency).
    fn needs_frequency(&self) -> Option<&str> {
        None
    }
    /// The earliest [`DeviceModel::next_breakpoint`] of the batch.
    fn next_breakpoint(&self, time: f64) -> Option<f64>;
    /// Sets a parameter of the named instance. Returns false when the batch
    /// has no such instance or parameter.
    fn set_parameter(&mut self, instance: &str, name: &str, value: f64) -> SimResult<bool>;
    /// See [`DeviceModel::drive`]. Returns false when the batch has no such instance.
    fn drive(&mut self, _instance: &str, _points: &Arc<[(f64, f64)]>) -> bool {
        false
    }
    /// The name of every instance with [`DeviceModel::tunables`], and these.
    fn tunables(&self) -> Vec<(String, Vec<Tunable>)> {
        Vec::new()
    }
    /// A batch of one instance alone, so that its contribution can be told
    /// from the others. A batch that lists tunables must support this.
    fn isolate(&self, _instance: &str) -> Option<Box<dyn DeviceBatch>> {
        None
    }
    /// Batches that together do the same and are as small as possible, so that
    /// sources of different frequencies can be told apart.
    fn split(&self) -> Vec<Box<dyn DeviceBatch>> {
        vec![self.clone_box()]
    }
    /// See [`DeviceModel::distortion_excitation`].
    fn distortion_excitation(&self, _tone: usize, _rhs: &mut [Complex64]) {}
    /// Every [`DeviceModel::port`] of the batch.
    fn ports(&self) -> Vec<Port> {
        Vec::new()
    }
    /// Every [`DeviceModel::signal_branch`] of the batch.
    fn signal_branches(&self) -> Vec<Unknown> {
        Vec::new()
    }
    /// Every [`DeviceModel::junction`] of the batch.
    fn junctions(&self) -> Vec<(Unknown, f64)> {
        Vec::new()
    }
    /// What devices say at the finished point in `cx`, which `is_first` in its analysis
    /// or not. Every point of an operating point analysis, a sweep or a transient
    /// analysis is asked once, in order.
    fn remarks(&self, _cx: &EvalContext<'_>, _is_first: bool, _out: &mut Vec<Remark>) {}
    /// Whether [`remarks`](Self::remarks) can ever add anything.
    fn has_remarks(&self) -> bool {
        false
    }
    /// See [`DeviceModel::query`].
    fn query(&self, instance: &str, name: &str, cx: &EvalContext<'_>) -> Option<f64>;
    /// The same with a guess of where the device stands in the batch, which becomes right. A
    /// second question then needs no search.
    fn query_near(
        &self,
        _place: &mut usize,
        instance: &str,
        name: &str,
        cx: &EvalContext<'_>,
    ) -> Option<f64> {
        self.query(instance, name, cx)
    }
    /// Asks the instances with these names for the same quantity and hands on what they know,
    /// with the number beside the name.
    fn query_each(
        &self,
        instances: &HashMap<&str, usize>,
        name: &str,
        cx: &EvalContext<'_>,
        take: &mut dyn FnMut(usize, f64),
    ) {
        for (instance, &number) in instances {
            if let Some(value) = self.query(instance, name, cx) {
                take(number, value);
            }
        }
    }
    /// Copies the batch, so that sweeps can run on several threads.
    fn clone_box(&self) -> Box<dyn DeviceBatch>;
}

impl Clone for Box<dyn DeviceBatch> {
    fn clone(&self) -> Self {
        self.as_ref().clone_box()
    }
}

/// The [`DeviceBatch`] of any [`DeviceModel`].
#[derive(Clone, Debug, Default)]
pub struct Batch<M>(pub Vec<M>);

impl<M: DeviceModel> DeviceBatch for Batch<M> {
    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.0.iter_mut().try_for_each(|device| device.set_temperature(options))
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        self.0.iter().for_each(|device| device.eval(cx, out));
    }

    fn is_linear(&self) -> bool {
        self.0.iter().all(DeviceModel::is_linear)
    }

    fn is_unlimited(&self) -> bool {
        self.0.iter().any(DeviceModel::is_unlimited)
    }

    fn is_proportional(&self) -> bool {
        self.0.iter().all(DeviceModel::is_proportional)
    }

    fn slow_devices(&self) -> usize {
        if self.0.first().is_some_and(DeviceModel::is_slow) { self.0.len() } else { 0 }
    }

    fn record(&self, index: usize, cx: &EvalContext<'_>, record: &mut Record) {
        self.0[index].record(cx, record);
    }

    fn can_rest(&self) -> bool {
        self.0.iter().all(DeviceModel::can_rest)
    }

    fn eval_controlled(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        take: &mut dyn FnMut(Vec<MatrixSlot>, &mut Stamps<'_>),
    ) -> bool {
        for device in &self.0 {
            let slots = device.controlled_slots();
            if slots.is_empty() {
                return false;
            }
            device.eval(cx, out);
            take(slots, out);
        }
        true
    }

    fn ac_excitation(&self, rhs: &mut [Complex64]) {
        self.0.iter().for_each(|device| device.ac_excitation(rhs));
    }

    fn lacks_noise(&self) -> Option<&str> {
        self.0.iter().find(|device| device.lacks_noise()).map(DeviceModel::name)
    }

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        self.0.iter().for_each(|device| device.noise(cx, out));
    }

    fn noise_at(&self, cx: &EvalContext<'_>, frequency: f64, out: &mut Vec<NoiseSource>) {
        self.0.iter().for_each(|device| device.noise_at(cx, frequency, out));
    }

    fn dispersion(&self, cx: &EvalContext<'_>, omega: f64, out: &mut Vec<(MatrixSlot, Complex64)>) {
        self.0.iter().for_each(|device| device.dispersion(cx, omega, out));
    }

    fn dispersive(&self, cx: &EvalContext<'_>) -> Option<&str> {
        self.0.iter().find(|device| device.is_dispersive(cx)).map(DeviceModel::name)
    }

    fn needs_frequency(&self) -> Option<&str> {
        self.0.iter().find(|device| device.needs_frequency()).map(DeviceModel::name)
    }

    fn next_breakpoint(&self, time: f64) -> Option<f64> {
        self.0.iter().filter_map(|device| device.next_breakpoint(time)).min_by(f64::total_cmp)
    }

    fn set_parameter(&mut self, instance: &str, name: &str, value: f64) -> SimResult<bool> {
        match self.0.iter_mut().find(|device| device.name() == instance) {
            Some(device) => device.set_parameter(name, value),
            None => Ok(false),
        }
    }

    fn drive(&mut self, instance: &str, points: &Arc<[(f64, f64)]>) -> bool {
        let device = self.0.iter_mut().find(|device| device.name() == instance);
        device.is_some_and(|device| device.drive(points))
    }

    fn tunables(&self) -> Vec<(String, Vec<Tunable>)> {
        let listed = self.0.iter().map(|device| (device.name().to_owned(), device.tunables()));
        listed.filter(|(_, tunables)| !tunables.is_empty()).collect()
    }

    fn isolate(&self, instance: &str) -> Option<Box<dyn DeviceBatch>> {
        let device = self.0.iter().find(|device| device.name() == instance)?;
        Some(Box::new(Self(vec![device.clone()])))
    }

    fn split(&self) -> Vec<Box<dyn DeviceBatch>> {
        self.0.iter().map(|device| Box::new(Self(vec![device.clone()])) as Box<_>).collect()
    }

    fn distortion_excitation(&self, tone: usize, rhs: &mut [Complex64]) {
        self.0.iter().for_each(|device| device.distortion_excitation(tone, rhs));
    }

    fn ports(&self) -> Vec<Port> {
        self.0.iter().filter_map(DeviceModel::port).collect()
    }

    fn signal_branches(&self) -> Vec<Unknown> {
        self.0.iter().filter_map(DeviceModel::signal_branch).collect()
    }

    fn junctions(&self) -> Vec<(Unknown, f64)> {
        self.0.iter().filter_map(DeviceModel::junction).collect()
    }

    fn query(&self, instance: &str, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        self.0.iter().find(|device| device.name() == instance)?.query(name, cx)
    }

    fn query_near(
        &self,
        place: &mut usize,
        instance: &str,
        name: &str,
        cx: &EvalContext<'_>,
    ) -> Option<f64> {
        if self.0.get(*place).is_none_or(|device| device.name() != instance) {
            *place = self.0.iter().position(|device| device.name() == instance)?;
        }
        self.0[*place].query(name, cx)
    }

    /// Goes through the devices once, so that the time grows with their number and not its square.
    fn query_each(
        &self,
        instances: &HashMap<&str, usize>,
        name: &str,
        cx: &EvalContext<'_>,
        take: &mut dyn FnMut(usize, f64),
    ) {
        for device in &self.0 {
            if let Some(&number) = instances.get(device.name())
                && let Some(value) = device.query(name, cx)
            {
                take(number, value);
            }
        }
    }

    fn clone_box(&self) -> Box<dyn DeviceBatch> {
        Box::new(self.clone())
    }
}
