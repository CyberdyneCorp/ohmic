//! A resistor, a capacitor, an inductor, a diode, and a resistor with
//! awkward names.

use super::Shared;
use super::abi::*;
use super::framework::*;

pub const fn version_03() -> [Descriptor; 5] {
    [
        describe::<Resistor>(),
        describe::<Capacitor>(),
        describe::<Inductor>(),
        describe::<Diode>(),
        describe::<Awkward>(),
    ]
}

pub const fn version_04() -> [Descriptor04; 5] {
    [
        extend::<Resistor>(),
        extend::<Capacitor>(),
        extend::<Inductor>(),
        extend::<Diode>(),
        extend::<Awkward>(),
    ]
}

const BOLTZMANN: f64 = 1.380_649e-23;
const CHARGE: f64 = 1.602_176_634e-19;
const CELSIUS: f64 = 273.15;

const ON_INSTANCE: u32 = PARAMETER_REAL | PARAMETER_INSTANCE;
const RESULT: u32 = PARAMETER_REAL | PARAMETER_OUTPUT;

/// The entries of a two-terminal device, with the signs of a conductance.
const BRANCH: &[JacobianEntry] = &[entry(0, 0, 0), entry(0, 1, 1), entry(1, 0, 2), entry(1, 1, 3)];
const SIGNS: [f64; 4] = [1.0, -1.0, -1.0, 1.0];

/// Spreads a slope over the entries of a branch.
fn branch(slope: f64) -> [f64; ENTRIES] {
    std::array::from_fn(|index| SIGNS.get(index).map_or(0.0, |sign| sign * slope))
}

macro_rules! names {
    ($($name:literal: $flags:expr),* $(,)?) => {
        &Shared { table: &[$(parameter({
            static NAME: Shared<[*const std::ffi::c_char; 1]> = Shared { table: [$name.as_ptr()] };
            &NAME.table
        }, $flags)),*] }
    };
}

/// `I(p,n) <+ V(p,n) / r`, with a temperature coefficient. `talk` makes it
/// print (1), stop with `$fatal` (2) or ask to finish (3) when evaluated.
struct Resistor;

impl Device for Resistor {
    const NAME: &'static std::ffi::CStr = c"va_Resistor";
    const TERMINALS: usize = 2;
    const NODES: &'static Shared<&'static [Node]> =
        &Shared { table: &[node(c"p", false), node(c"n", false)] };
    const ENTRIES: &'static [JacobianEntry] = BRANCH;
    const NOISE: &'static Shared<&'static [NoiseSource]> = &Shared {
        table: &[NoiseSource {
            name: c"thermal".as_ptr(),
            nodes: NodePair { first: 0, second: 1 },
        }],
    };
    const NOISE_TYPES: &'static [u32] = &[0];
    const PARAMETERS: &'static Shared<&'static [ParamOpvar]> = names![
        c"R": ON_INSTANCE,
        c"$mfactor": ON_INSTANCE,
        c"TC1": PARAMETER_REAL,
        c"talk": PARAMETER_INTEGER,
        c"label": PARAMETER_TEXT,
        c"i": RESULT,
    ];
    const COUNTS: [usize; 3] = [2, 3, 1];
    const DEFAULTS: &'static [f64] = &[1e3, 1.0, 0.0, 0.0, 0.0];

    fn setup(instance: &mut Instance) -> Result<(), u32> {
        if instance.slots[0].real() > 0.0 { Ok(()) } else { Err(0) }
    }

    fn eval(instance: &mut Instance, point: &Evaluation) -> Results {
        let nominal = point.simparam(c"tnom") + CELSIUS;
        let slots = &instance.slots;
        let factor = 1.0 + slots[2].real() * (instance.kelvin - nominal);
        let conductance = slots[1].real() / (slots[0].real() * factor);
        let current = conductance * (point.node(instance, 0) - point.node(instance, 1));
        let mut flags = 0;
        match slots[3].integer() {
            1 => point.display(c"hello\n", 1),
            2 => {
                point.display(c"too hot\n", LOG_FATAL);
                flags = RETURN_FATAL;
            }
            3 => flags = RETURN_FINISH,
            _ => {}
        }
        instance.slots[5].set(current);
        Results {
            f: [current, -current, 0.0],
            g: branch(conductance),
            noise: [[4.0 * BOLTZMANN * instance.kelvin * conductance, 0.0], [0.0; 2], [0.0; 2]],
            flags,
            ..NOTHING
        }
    }
}

/// `I(p,n) <+ V(p,n) / (r * m)`. Here `m` is not the multiplier, and the result
/// `R` differs from the parameter `r` only in case.
struct Awkward;

impl Device for Awkward {
    const NAME: &'static std::ffi::CStr = c"va_awkward";
    const TERMINALS: usize = 2;
    const NODES: &'static Shared<&'static [Node]> =
        &Shared { table: &[node(c"p", false), node(c"n", false)] };
    const ENTRIES: &'static [JacobianEntry] = BRANCH;
    const PARAMETERS: &'static Shared<&'static [ParamOpvar]> = names![
        c"$mfactor": ON_INSTANCE,
        c"m": ON_INSTANCE,
        c"r": ON_INSTANCE,
        c"R": RESULT,
    ];
    const COUNTS: [usize; 3] = [3, 0, 1];
    const DEFAULTS: &'static [f64] = &[1.0, 1.0, 1e3];

    fn eval(instance: &mut Instance, point: &Evaluation) -> Results {
        let [copies, m, r] = std::array::from_fn(|index| instance.slots[index].real());
        let conductance = copies / (r * m);
        let current = conductance * (point.node(instance, 0) - point.node(instance, 1));
        instance.slots[3].set(1.0 / conductance);
        Results { f: [current, -current, 0.0], g: branch(conductance), ..NOTHING }
    }
}

/// `I(p,n) <+ ddt(c * V(p,n))`.
struct Capacitor;

impl Device for Capacitor {
    const NAME: &'static std::ffi::CStr = c"va_capacitor";
    const TERMINALS: usize = 2;
    const NODES: &'static Shared<&'static [Node]> =
        &Shared { table: &[with_charge(node(c"p", false), 0), with_charge(node(c"n", false), 1)] };
    const ENTRIES: &'static [JacobianEntry] = BRANCH;
    const PARAMETERS: &'static Shared<&'static [ParamOpvar]> =
        names![c"c": ON_INSTANCE, c"$mfactor": ON_INSTANCE];
    const COUNTS: [usize; 3] = [2, 0, 0];
    const DEFAULTS: &'static [f64] = &[1e-12, 1.0];

    fn eval(instance: &mut Instance, point: &Evaluation) -> Results {
        let capacitance = instance.slots[0].real() * instance.slots[1].real();
        let charge = capacitance * (point.node(instance, 0) - point.node(instance, 1));
        Results { q: [charge, -charge, 0.0], c: branch(capacitance), ..NOTHING }
    }
}

/// `V(p,n) <+ ddt(l * I(p,n))`, which needs the current as an unknown.
struct Inductor;

impl Device for Inductor {
    const NAME: &'static std::ffi::CStr = c"va_inductor";
    const TERMINALS: usize = 2;
    const NODES: &'static Shared<&'static [Node]> = &Shared {
        table: &[node(c"p", false), node(c"n", false), with_charge(node(c"flow(br)", true), 2)],
    };
    const ENTRIES: &'static [JacobianEntry] =
        &[entry(0, 2, 0), entry(1, 2, 1), entry(2, 0, 2), entry(2, 1, 3), entry(2, 2, 4)];
    const PARAMETERS: &'static Shared<&'static [ParamOpvar]> =
        names![c"l": ON_INSTANCE, c"$mfactor": ON_INSTANCE];
    const COUNTS: [usize; 3] = [2, 0, 0];
    const DEFAULTS: &'static [f64] = &[1e-9, 1.0];

    fn eval(instance: &mut Instance, point: &Evaluation) -> Results {
        let inductance = instance.slots[0].real() / instance.slots[1].real();
        let current = point.node(instance, 2);
        let volts = point.node(instance, 0) - point.node(instance, 1);
        Results {
            f: [current, -current, volts],
            q: [0.0, 0.0, -inductance * current],
            g: [1.0, -1.0, 1.0, -1.0, 0.0, 0.0, 0.0],
            c: [0.0, 0.0, 0.0, 0.0, -inductance, 0.0, 0.0],
            ..NOTHING
        }
    }
}

/// An ideal junction with series resistance, depletion charge, transit time
/// and limiting. Without resistance the inner node collapses into the anode.
struct Diode;

/// Thermal noise of the resistance, shot noise and flicker noise.
const DIODE_NOISE: [NoiseSource; 3] = [
    NoiseSource { name: c"thermal_rs".as_ptr(), nodes: NodePair { first: 0, second: 2 } },
    NoiseSource { name: c"shot".as_ptr(), nodes: NodePair { first: 2, second: 1 } },
    NoiseSource { name: c"flicker".as_ptr(), nodes: NodePair { first: 2, second: 1 } },
];

impl Device for Diode {
    const NAME: &'static std::ffi::CStr = c"va_diode";
    const TERMINALS: usize = 2;
    const NODES: &'static Shared<&'static [Node]> = &Shared {
        table: &[
            node(c"A", false),
            with_charge(node(c"C", false), 1),
            with_charge(node(c"AI", false), 2),
        ],
    };
    const ENTRIES: &'static [JacobianEntry] = &[
        entry(0, 0, 0),
        entry(0, 2, 1),
        entry(2, 0, 2),
        entry(2, 2, 3),
        entry(2, 1, 4),
        entry(1, 2, 5),
        entry(1, 1, 6),
    ];
    const COLLAPSIBLE: &'static [NodePair] = &[NodePair { first: 2, second: 0 }];
    const NOISE: &'static Shared<&'static [NoiseSource]> = &Shared { table: &DIODE_NOISE };
    const NOISE_TYPES: &'static [u32] = &[0, 0, 1];
    const PARAMETERS: &'static Shared<&'static [ParamOpvar]> = names![
        c"$mfactor": ON_INSTANCE,
        c"Rs": ON_INSTANCE,
        c"IS": PARAMETER_REAL,
        c"N": PARAMETER_REAL,
        c"cj0": PARAMETER_REAL,
        c"vj": PARAMETER_REAL,
        c"tt": PARAMETER_REAL,
        c"kf": PARAMETER_REAL,
        c"id": RESULT,
        c"gd": RESULT,
        c"vd": RESULT,
    ];
    const COUNTS: [usize; 3] = [2, 6, 3];
    const DEFAULTS: &'static [f64] = &[1.0, 0.0, 1e-14, 1.0, 0.0, 1.0, 0.0, 0.0];
    const STATES: u32 = 1;

    fn setup(instance: &mut Instance) -> Result<(), u32> {
        let slots = &instance.slots;
        for id in [2, 3] {
            if slots[id].real() <= 0.0 {
                return Err(id as u32);
            }
        }
        instance.collapsed[0] = slots[1].real() == 0.0;
        Ok(())
    }

    fn eval(instance: &mut Instance, point: &Evaluation) -> Results {
        let [m, rs, is, n, cj0, vj, tt, kf] =
            std::array::from_fn(|index| instance.slots[index].real());
        let scale = n * BOLTZMANN * instance.kelvin / CHARGE;
        let critical = scale * (scale / (std::f64::consts::SQRT_2 * is)).ln();
        let outer = point.node(instance, 0);
        let (cathode, inner) = (point.node(instance, 1), point.node(instance, 2));
        let (volts, limited) = point.limit(instance, inner - cathode, scale, critical);
        let offset = volts - (inner - cathode);

        let growth = (volts / scale).exp();
        let gmin = point.simparam(c"gmin");
        let current = m * (is * (growth - 1.0) + gmin * volts);
        let slope = m * (is * growth / scale + gmin);
        let (depletion, capacitance) = depletion(volts, cj0, vj);
        let charge = m * depletion + tt * current;
        let capacitance = m * capacitance + tt * slope;
        // A collapsed node makes both ends of the resistance one.
        let series = if rs > 0.0 { m / rs } else { 0.0 };
        let through = series * (outer - inner);

        for (id, value) in [(8, current), (9, slope), (10, volts)] {
            instance.slots[id].set(value);
        }
        let spread = |value: f64| [0.0, -value, value];
        Results {
            f: [through, -current, current - through],
            q: spread(charge),
            lim_f: spread(slope * offset),
            lim_q: spread(capacitance * offset),
            g: diode_slopes(series, slope),
            c: diode_slopes(0.0, capacitance),
            noise: [
                [4.0 * BOLTZMANN * instance.kelvin * series, 0.0],
                [2.0 * CHARGE * current.abs(), 0.0],
                [m * kf * (current / m).abs(), 1.0],
            ],
            flags: if limited { RETURN_LIMITED } else { 0 },
        }
    }
}

/// The derivatives of a diode with these slopes, in the order of its entries.
fn diode_slopes(series: f64, junction: f64) -> [f64; ENTRIES] {
    [series, -series, -series, series + junction, -junction, -junction, junction]
}

/// Depletion charge and its derivative for a grading coefficient of 1/2,
/// continued along the tangent above half the built-in voltage.
fn depletion(volts: f64, cj0: f64, vj: f64) -> (f64, f64) {
    let charge = |v: f64| 2.0 * cj0 * vj * (1.0 - (1.0 - v / vj).sqrt());
    let capacitance = |v: f64| cj0 / (1.0 - v / vj).sqrt();
    let knee = vj / 2.0;
    if volts < knee {
        return (charge(volts), capacitance(volts));
    }
    let start = capacitance(knee);
    let slope = start / vj;
    let beyond = volts - knee;
    (charge(knee) + beyond * (start + slope * beyond / 2.0), start + slope * beyond)
}
