# Your own device model

Your program can add device models that are written in Rust. A netlist then uses them like the built-in ones, and every analysis works with them.
This page builds a part whose current grows with the cube of its voltage.

If expressions are enough, you need no Rust: `B1 a b i={1u*v(a,b) + 1m*v(a,b)^3}` in a netlist is the same part without its
capacitance. A model of your own is worth the work when it has inner nodes, stored charge or noise, or when there are many copies of it.

## What a model computes

Ohmic solves `f(x) + dq(x)/dt = 0`. Here `x` holds all node voltages, and some currents. For a device this means:

| Part | Is | In this example |
| --- | --- | --- |
| `f` | The current that leaves each node through the device, if nothing changes | `i = g1 v + g3 v³` |
| `q` | The charge that the device holds at each node | `q = c v` |
| `G` | The derivatives of `f` by the voltages | `g1 + 3 g3 v²` |
| `C` | The derivatives of `q` | `c` |

The model never sees a time step. Ohmic integrates the charge, linearises for `.ac`, and does all else with these four.

The sign of a current is positive where it **leaves** a node through the device. A current from node `a` to node `b` is therefore added to `a` and
subtracted from `b`. Its derivatives go into four places of the matrix, one for each pair of equation and voltage:

| Equation of | by `v(a)` | by `v(b)` |
| --- | --- | --- |
| `a` | `+G` | `-G` |
| `b` | `-G` | `+G` |

## The program

Besides the crates of the [first program](README.md#add-it-to-a-project), it needs the one with the interface of devices:

```toml
[dependencies]
ohmic-device = "0.5"
```

A netlist reaches models from outside through three traits:

- `DeviceModel` is one device. Only its name and `eval`, which adds the four parts, are required.
- `ModelLibrary` names the model types and builds the devices.
- `ModelHost` finds a library by the name after `.hdl`. That statement usually reads
  [models in Verilog-A](../guide/verilog-a.md), and still does for every name that the host does not know. The devices are `N` elements.

```rust
use std::path::Path;
use std::sync::Arc;

use ohmic_base::{CancelToken, MatrixSlot, SimError, SimResult, Unknown};
use ohmic_device::outside::{Allowance, ModelHost, ModelLibrary, install};
use ohmic_device::{
    Batch, DeviceBatch, DeviceModel, ElementSpec, EvalContext, Layout, Options, Stamps,
};
use ohmic_session::{BatchSettings, Session};

const PARAMETERS: [&str; 3] = ["g1", "g3", "c"];

/// A part with the current `g1 v + g3 v^3` and the charge `c v`.
#[derive(Clone)]
struct Clamp {
    name: String,
    ends: [Unknown; 2],
    /// Places in the matrix: (a, a), (a, b), (b, a) and (b, b).
    slots: [MatrixSlot; 4],
    values: [f64; 3],
}

impl Clamp {
    fn new(spec: &ElementSpec, layout: &mut dyn Layout) -> SimResult<Self> {
        let refuse = |message: String| SimError::Device { instance: spec.name.clone(), message };
        let &[a, b] = &spec.terminals[..] else {
            return Err(refuse("a clamp has two nodes".to_owned()));
        };
        let card = spec.model.as_ref().ok_or_else(|| refuse("it needs a model".to_owned()))?;
        // A parameter that nobody knows is a typing error, so it must not pass in silence.
        let mut given = card.params.iter().chain(spec.params.iter());
        if let Some((name, _)) = given.find(|(name, _)| !PARAMETERS.contains(name)) {
            return Err(refuse(format!("a clamp has no parameter `{name}`")));
        }
        // Those of the element go before those of the model.
        let value = |name| spec.params.number(name).or(card.params.number(name)).unwrap_or(0.0);

        layout.begin_device();
        let slots = [(a, a), (a, b), (b, a), (b, b)].map(|(row, column)| layout.entry(row, column));
        Ok(Self { name: spec.name.clone(), ends: [a, b], slots, values: PARAMETERS.map(value) })
    }
}

impl DeviceModel for Clamp {
    fn name(&self) -> &str {
        &self.name
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let [a, b] = self.ends;
        let [g1, g3, c] = self.values;
        let v = cx.across(a, b);
        let current = g1 * v + g3 * v.powi(3);
        let conductance = g1 + 3.0 * g3 * v * v;
        for (node, sign) in [(a, 1.0), (b, -1.0)] {
            out.add_f(node, sign * current);
            out.add_q(node, sign * c * v);
        }
        for (slot, sign) in self.slots.into_iter().zip([1.0, -1.0, -1.0, 1.0]) {
            out.add_g(slot, sign * conductance);
            out.add_c(slot, sign * c);
        }
    }

    /// For sweeps of a device, and for `alter`.
    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let Some(index) = PARAMETERS.iter().position(|known| *known == name) else {
            return Ok(false);
        };
        self.values[index] = value;
        Ok(true)
    }
}

struct MyParts;

impl ModelHost for MyParts {
    /// The path starts with the folder of the netlist, so only its end counts.
    fn open(&self, path: &Path) -> Result<Option<Arc<dyn ModelLibrary>>, String> {
        let is_known = path.ends_with("my_parts");
        Ok(is_known.then(|| Arc::new(Self) as Arc<dyn ModelLibrary>))
    }
}

impl ModelLibrary for MyParts {
    fn kinds(&self) -> Vec<String> {
        vec!["clamp".to_owned()]
    }

    fn build(
        &self,
        elements: &[ElementSpec],
        _options: &Options,
        layout: &mut dyn Layout,
        _allowance: &mut Allowance,
    ) -> SimResult<Vec<Box<dyn DeviceBatch>>> {
        let devices: SimResult<Vec<Clamp>> =
            elements.iter().map(|spec| Clamp::new(spec, layout)).collect();
        Ok(vec![Box::new(Batch(devices?))])
    }
}

const NETLIST: &str = "A source with a clamp
.hdl my_parts
.model small clamp g1=1u g3=1m
V1 in  0   dc 10 ac 1
R1 in  out 1k
N1 out 0   small c=1n
.op
.ac dec 10 1k 1meg
.meas op level find v(out)
.meas ac low  find vm(out) at=1k
.meas ac high find vm(out) at=1meg
.end
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Once in a program, before the first netlist.
    assert!(install(Box::new(MyParts)));

    let (session, loaded) = Session::parse("clamp.cir".into(), NETLIST.to_owned(), &[]);
    let session = session.ok_or_else(|| format!("{:?}", loaded.diagnostics))?;
    let cancel = CancelToken::default();
    let points = session.run_all(&BatchSettings::new(&cancel))?;
    let measured: Result<Vec<f64>, String> = points[0]
        .analyses
        .iter()
        .flat_map(|analysis| &analysis.measurements)
        .map(|measurement| measurement.value.clone())
        .collect();
    let [level, low, high] = measured?[..] else { return Err("a result is missing".into()) };

    // At 2 V the clamp takes 8.002 mA, and the resistor delivers 8 mA.
    assert!((level - 2.0).abs() < 2e-4);
    // For small signals it is a resistor of 1 / (3 g3 v²) = 83 ohms ...
    assert!((low - 0.0769).abs() < 1e-4);
    // ... with a capacitor of 1 nF across it.
    assert!((high - 0.0693).abs() < 1e-4);
    Ok(())
}
```

Mistakes show up at the right place without more work. `N1 out 0 small g7=1` is the error ``n1: a clamp has no parameter `g7` `` with the position of
this element in the netlist.

## Check the derivatives

A wrong derivative rarely gives a wrong operating point. Newton's method only needs more steps, or finds nothing. But the results of `.ac`, `.noise` and other
small-signal analyses are then wrong, and nothing says so. So compare every derivative with a difference of two evaluations, in a test:

```rust
use ohmic_base::{MatrixSlot, Unknown};
use ohmic_device::{CircuitLayout, DeviceModel, EvalContext, Layout, Options, Stamps, Topology};

/// A part from a node to ground with the current `v^3`.
#[derive(Clone)]
struct Cube {
    node: Unknown,
    slot: MatrixSlot,
}

impl DeviceModel for Cube {
    fn name(&self) -> &str {
        "n1"
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let v = cx.at(self.node);
        out.add_f(self.node, v.powi(3));
        out.add_g(self.slot, 3.0 * v * v);
    }
}

/// The parts `f` and `q` by unknown, and `G` and `C` by matrix slot.
fn evaluate(device: &impl DeviceModel, topology: &Topology, x: &[f64]) -> [Vec<f64>; 4] {
    let (unknowns, entries) = (topology.unknowns.len(), topology.entries.len());
    let [mut f, mut q] = [vec![0.0; unknowns], vec![0.0; unknowns]];
    let [mut g, mut c] = [vec![0.0; entries], vec![0.0; entries]];
    let state = vec![0.0; topology.states];
    let cx = EvalContext::of_result(x, &state, &[], None, &Options::default());
    device.eval(
        &cx,
        &mut Stamps {
            f: &mut f,
            q: &mut q,
            g: &mut g,
            c: &mut c,
            charges: &mut vec![0.0; topology.charges],
            charge_slopes: &mut vec![0.0; topology.charge_slopes.len()],
            next_state: &mut state.clone(),
            limited: false,
            details: None,
        },
    );
    [f, q, g, c]
}

/// The largest difference between a derivative of the device and a measured one.
fn worst_error(device: &impl DeviceModel, topology: &Topology, x: &[f64]) -> f64 {
    let step = 1e-5;
    let [_, _, g, c] = evaluate(device, topology, x);
    let mut worst: f64 = 0.0;
    // Entry 0 collects what belongs to ground, and is not used.
    for (slot, (row, column)) in topology.entries.iter().enumerate().skip(1) {
        let moved = |by: f64| {
            let mut x = x.to_vec();
            x[column.index()] += by;
            evaluate(device, topology, &x)
        };
        let ([f1, q1, ..], [f0, q0, ..]) = (moved(step), moved(-step));
        let slope = |after: &[f64], before: &[f64]| {
            (after[row.index()] - before[row.index()]) / (2.0 * step)
        };
        worst = worst.max((slope(&f1, &f0) - g[slot]).abs());
        worst = worst.max((slope(&q1, &q0) - c[slot]).abs());
    }
    worst
}

fn main() {
    let mut layout = CircuitLayout::new();
    let node = layout.node("a");
    let device = Cube { node, slot: layout.entry(node, node) };
    let topology = layout.finish();

    // The first unknown is ground.
    for v in [-2.0, 0.0, 0.7, 3.0] {
        assert!(worst_error(&device, &topology, &[0.0, v]) < 1e-6);
    }
}
```

The two functions work for any device without state.

## More that a model can do

| To | Use |
| --- | --- |
| Have inner nodes, as for a series resistance | `layout.node_behind(...)` |
| Have a current as an unknown, as a voltage source does | `layout.branch(...)` |
| Have another unknown, such as a charge or a temperature | `layout.internal_node(...)`, and `layout.set_size(...)` with how large it and the terms of its equation usually are, see [below](#other-unknowns) |
| Depend on temperature | `set_temperature`, which is called before the first evaluation. `ModelLibrary::build` has to call it, as `ohmic_models::kit::push` does |
| Have noise | `noise`, which lists currents with their density |
| Show quantities as `@n1[gm]` | `query` |
| Have corners in time, as sources do | `next_breakpoint` |
| Hold steep curves in check, such as an exponential | A limited voltage, state from `layout.state()`, and `Stamps::limited`; or `is_unlimited`, which makes the engine take shorter steps |
| Keep the time steps short enough for its charge | `layout.charge(...)` and `Stamps::store`, in addition to `add_q` |

### Other unknowns

To the engine an unknown is a voltage or a current: a change of a node counts from `vntol`, 1 uV, and what is left in its equation from `abstol`, 1 pA. A charge of
1e-15 C would be lost in that, and in the rounding errors of the voltages beside it. A device says how large such a quantity is, once, where it asks for the node:

```rust
use ohmic_base::{SimResult, Unknown};
use ohmic_device::{Layout, UnknownSize};

fn own_unknowns(name: &str, layout: &mut dyn Layout) -> SimResult<[Unknown; 2]> {
    // About 1 fC. The equation is `q - q(v) = 0`, in coulombs as well.
    let charge = layout.internal_node(name, "charge");
    layout.set_size(charge, UnknownSize { value: 1e-15, equation: 1e-15 })?;
    // About 1000 K. The heat in its equation is about 1 uW.
    let temperature = layout.internal_node(name, "temperature");
    layout.set_size(temperature, UnknownSize { value: 1e3, equation: 1e-6 })?;
    Ok([charge, temperature])
}
```

Every analysis then multiplies the tolerances of this unknown by `value` and those of its equation by `equation`, and results are what they would be if you had
divided both by these numbers in the device. The order of magnitude is enough. Results show the unknown in its own unit. Without a call both numbers are 1.
Without them the charge above lets `.hb` and `.pss` fail, and the temperature makes `.disto` wrong.

An exponential without a limit grows beyond every number in a few iterations. `ohmic_models::limit::junction` is the usual rule for a
junction. `ohmic_models::kit` has more tools of the built-in models: `Dual` numbers, which carry their derivatives along, so that you do not write
them by hand; `Flow` and `Controls`, which fill the matrix and limit voltages; and the constants of physics.

## Limits

- One host serves the whole process, and it cannot be changed. `install` returns false when there is one already.
- The host is asked before the file is looked for, whatever `NetlistFiles` allows. A host that reads files itself has to keep to those rules.
- The elements have the letter `N`, and `.hdl` must be in the netlist, or in a file that it includes.
- An `m=` of a subcircuit around the element arrives as the parameter `$mfactor`, which `ohmic_device::outside::COPIES` names. The example refuses it, as any
  unknown parameter. A model that takes it multiplies all four parts by it.
- Neither the program `ohmic` nor the web page knows your model. Only a program that installs it does.
- This interface is the one that Ohmic uses itself, and it changes when Ohmic needs it to.
