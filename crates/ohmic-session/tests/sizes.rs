//! Devices whose unknowns are neither voltages nor currents: a charge of 1e-15 C and a temperature
//! of 1000 K. With a size for them they must behave as if their author had scaled them.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::Path;
use std::sync::{Arc, Once};

use ohmic_base::{CancelToken, MatrixSlot, SimResult, Unknown};
use ohmic_device::outside::{Allowance, ModelHost, ModelLibrary, install};
use ohmic_device::{
    Batch, DeviceBatch, DeviceModel, ElementSpec, EvalContext, Layout, Options, Stamps, UnknownSize,
};
use ohmic_results::Table;
use ohmic_session::{AnalysisOutcome, BatchSettings, Session};

/// How a device treats its own unknown: the parameter `how`.
const BY_HAND: f64 = 0.0;
const SIZED: f64 = 1.0;
const PLAIN: f64 = 2.0;

/// A part between a node and ground with an unknown of its own.
#[derive(Clone)]
struct Part {
    name: String,
    is_heater: bool,
    node: Unknown,
    own: Unknown,
    /// The own unknown and its equation are written in these units.
    unit: UnknownSize,
    /// By the row and then the column: the node, and the own unknown.
    slots: [[MatrixSlot; 2]; 2],
}

/// The size of the own unknown and its equation: a charge in coulombs, or a temperature in
/// kelvins with an equation in watts.
const fn size_of(is_heater: bool) -> UnknownSize {
    if is_heater {
        UnknownSize { value: 1e3, equation: 1e-6 }
    } else {
        UnknownSize { value: 1e-15, equation: 1e-15 }
    }
}

impl Part {
    fn new(spec: &ElementSpec, layout: &mut dyn Layout) -> SimResult<Self> {
        let card = spec.model.as_ref().unwrap();
        let how = card.params.number("how").unwrap();
        let is_heater = card.kind == "heater";
        layout.begin_device();
        let node = spec.terminals[0];
        let own = layout.internal_node(&spec.name, "own");
        if how == SIZED {
            layout.set_size(own, size_of(is_heater))?;
        }
        let unit = if how == BY_HAND { size_of(is_heater) } else { UnknownSize::USUAL };
        let slots = [node, own].map(|row| [node, own].map(|column| layout.entry(row, column)));
        Ok(Self { name: spec.name.clone(), is_heater, node, own, unit, slots })
    }

    /// The currents and charges of both equations at a voltage and the own quantity, and their
    /// derivatives by these two.
    fn values(&self, v: f64, own: f64) -> [([f64; 2], [[f64; 2]; 2]); 2] {
        if self.is_heater {
            // 1 Mohm at 300 K, which loses 0.3 of its conductance by 1000 K, with a time
            // constant of 1 us.
            let (loss, warm, stored) = (1e-9, 1.0 + 6e-4 * (own - 300.0), 1e-15);
            let g = 1e-6 / warm;
            let by_own = -g * 6e-4 / warm;
            return [
                (
                    [g * v, loss * (own - 300.0) - g * v * v],
                    [[g, by_own * v], [-2.0 * g * v, loss - by_own * v * v]],
                ),
                ([0.0, stored * own], [[0.0, 0.0], [0.0, stored]]),
            ];
        }
        // A smooth knee at 0 V, and the charge of 1 fF that grows with the voltage.
        let (step, scale) = (v / 0.05, 5e-7);
        let share = 1.0 / (1.0 + (-step).exp());
        let current = scale * step.exp().ln_1p();
        let slope = scale / 0.05 * share;
        let charge = 1e-15 * (v + 0.4 * v * v);
        let capacitance = 1e-15 * (1.0 + 0.8 * v);
        [
            ([current, own - charge], [[slope, 0.0], [-capacitance, 1.0]]),
            ([own, 0.0], [[0.0, 1.0], [0.0, 0.0]]),
        ]
    }
}

impl DeviceModel for Part {
    fn name(&self) -> &str {
        &self.name
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let UnknownSize { value, equation } = self.unit;
        let [currents, charges] = self.values(cx.at(self.node), cx.at(self.own) * value);
        for (row, unknown) in [self.node, self.own].into_iter().enumerate() {
            let unit = [1.0, equation][row];
            out.add_f(unknown, currents.0[row] / unit);
            out.add_q(unknown, charges.0[row] / unit);
            for column in 0..2 {
                let factor = [1.0, value][column] / unit;
                out.add_g(self.slots[row][column], currents.1[row][column] * factor);
                out.add_c(self.slots[row][column], charges.1[row][column] * factor);
            }
        }
    }
}

struct Parts;

impl ModelHost for Parts {
    fn open(&self, path: &Path) -> Result<Option<Arc<dyn ModelLibrary>>, String> {
        Ok(path.ends_with("parts").then(|| Arc::new(Self) as Arc<dyn ModelLibrary>))
    }
}

impl ModelLibrary for Parts {
    fn kinds(&self) -> Vec<String> {
        ["junction", "heater"].map(str::to_owned).to_vec()
    }

    fn build(
        &self,
        elements: &[ElementSpec],
        _options: &Options,
        layout: &mut dyn Layout,
        _allowance: &mut Allowance,
    ) -> SimResult<Vec<Box<dyn DeviceBatch>>> {
        let devices: SimResult<Vec<Part>> =
            elements.iter().map(|spec| Part::new(spec, layout)).collect();
        Ok(vec![Box::new(Batch(devices?))])
    }
}

fn run(kind: &str, how: f64, lines: &str) -> Vec<AnalysisOutcome> {
    static HOST: Once = Once::new();
    HOST.call_once(|| assert!(install(Box::new(Parts))));
    let text = format!("test\n.hdl parts\n.model own {kind} how={how}\n{lines}\n.end\n");
    let (session, loaded) = Session::parse("deck.cir".into(), text, &[]);
    let session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let cancel = CancelToken::default();
    let mut point = session.run_all(&BatchSettings::new(&cancel)).unwrap().remove(0);
    assert!(point.error.is_none(), "{:?}", point.error);
    std::mem::take(&mut point.analyses)
}

fn column<'a>(table: &'a Table, name: &str) -> Option<&'a [f64]> {
    let at = table.info.variables.iter().position(|variable| variable.name == name)?;
    Some(&table.columns[at])
}

/// The largest difference of two columns relative to the largest value.
fn distance(left: &[f64], right: &[f64]) -> f64 {
    assert_eq!(left.len(), right.len());
    let largest = left.iter().fold(0.0, |most: f64, value| most.max(value.abs()));
    let gaps = left.iter().zip(right).map(|(a, b)| (a - b).abs());
    gaps.fold(0.0, f64::max) / largest.max(1e-30)
}

const JUNCTION: &str = "V1 in 0 dc 0.3 ac 1 sin(0.3 0.5 1g)\nR1 in a 100k\nN1 a own\n";
const HEATER: &str = "V1 in 0 dc 30 ac 1 sin(25 10 200k)\nR1 in a 100k\nN1 a own\n";

/// A device that states a size gives what one gives that is scaled by hand: the same steps,
/// iterations and results in every analysis.
#[test]
fn a_size_is_as_good_as_scaling_by_hand() {
    for (kind, circuit, analyses) in [
        (
            "junction",
            JUNCTION,
            [
                ".op",
                ".dc V1 -1 1 0.1",
                ".ac dec 3 10meg 10g",
                ".noise v(a) V1 dec 3 10meg 10g",
                ".tran 20p 5n",
                ".pz in 0 a 0 vol pol",
                ".disto dec 3 10meg 10g",
                ".hb 1g 12",
                ".hb 1g 5 f2=0.9g harmonics2=3",
                ".pnoise v(a) V1 dec 2 1meg 10meg fund=1g f2=0.9g harmonics=5 harmonics2=3",
                ".pss 1g 2n a 64 6",
                ".pnoise v(a) V1 dec 2 1meg 10meg fund=1g settle=2n",
            ],
        ),
        (
            "heater",
            HEATER,
            [
                ".op",
                ".dc V1 -40 40 4",
                ".ac dec 3 1k 1meg",
                ".noise v(a) V1 dec 3 1k 1meg",
                ".tran 50n 20u",
                ".pz in 0 a 0 vol pol",
                ".disto dec 3 1k 1meg",
                ".hb 200k 12",
                ".hb 200k 5 f2=180k harmonics2=3",
                ".pnoise v(a) V1 dec 2 1k 10k fund=200k f2=180k harmonics=5 harmonics2=3",
                ".pss 200k 20u a 64 6",
                ".pnoise v(a) V1 dec 2 1k 10k fund=200k settle=20u",
            ],
        ),
    ] {
        let circuit = circuit.replace("ac 1", "ac 1 distof1 1 0");
        for (analysis, reltol) in analyses.iter().flat_map(|one| [(one, 1e-3), (one, 1e-6)]) {
            let lines = format!("{circuit}.options reltol={reltol}\n{analysis}");
            let results = [BY_HAND, SIZED].map(|how| run(kind, how, &lines).remove(0));
            let what = format!("{kind}, {analysis}, {reltol}");
            let errors: Vec<_> = results.iter().map(|found| &found.error).collect();
            assert!(errors.iter().all(|error| error.is_none()), "{what}: {errors:?}");
            for (hand, sized) in results[0].tables.iter().zip(&results[1].tables) {
                if matches!(hand.info.analysis, "hberror" | "pssinfo" | "pnoiseinfo") {
                    continue;
                }
                for variable in &hand.info.variables {
                    let name = &variable.name;
                    let [hand, sized] = [hand, sized].map(|table| column(table, name).unwrap());
                    let is_own = name == "v(n1#own)";
                    let unit = if is_own { size_of(kind == "heater").value } else { 1.0 };
                    let sized: Vec<f64> = sized.iter().map(|value| value / unit).collect();
                    let distance = distance(hand, &sized);
                    // Distortion comes from differences of derivatives, with fewer digits.
                    let allowed = if analysis.starts_with(".disto") { 1e-5 } else { 1e-8 };
                    assert!(distance < allowed, "{what}: {name} differs by {distance:e}");
                }
            }
        }
    }
}

/// Without a size the tolerances and the rounding errors of voltages hide the charge, and those
/// of the temperature are too tight. These analyses then fail or are wrong.
#[test]
fn without_a_size_it_goes_wrong() {
    let hb = format!("{JUNCTION}.hb 1g 12");
    let shooting = format!("{JUNCTION}.pss 1g 2n a 64 6");
    for lines in [hb, shooting] {
        assert!(run("junction", SIZED, &lines)[0].error.is_none(), "{lines}");
        assert!(run("junction", PLAIN, &lines)[0].error.is_some(), "{lines}");
    }
    let circuit = HEATER.replace("ac 1", "ac 1 distof1 1 0");
    let third = |how| {
        let mut outcome = run("heater", how, &format!("{circuit}.disto dec 3 1k 1meg")).remove(0);
        let table = outcome.tables.pop().unwrap();
        column(&table, "v(a)").unwrap().to_vec()
    };
    let hand = third(BY_HAND);
    assert!(distance(&hand, &third(SIZED)) < 1e-5);
    assert!(distance(&hand, &third(PLAIN)) > 0.1);
}

/// A mixer whose junction has its charge as an unknown gives the same for any `reltol`.
#[test]
fn a_mixer_converges_at_a_tight_tolerance() {
    let circuit = "Vlo lo 0 sin(0.3 0.5 1g)\nVrf rf lo sin(0 20m 0.9g)\nR1 rf a 100k\nN1 a own\n";
    let at = |reltol: &str| {
        let lines = format!("{circuit}.options reltol={reltol}\n.hb 1g 12 f2=0.9g harmonics2=3");
        let outcome = run("junction", SIZED, &lines).remove(0);
        assert!(outcome.error.is_none(), "{reltol}: {:?}", outcome.error);
        column(&outcome.tables[0], "v(a)").unwrap().to_vec()
    };
    let exact = at("1e-9");
    for (reltol, allowed) in [("1e-3", 1e-4), ("1e-5", 1e-6), ("1e-7", 1e-8)] {
        let distance = distance(&exact, &at(reltol));
        assert!(distance < allowed, "{reltol}: {distance:e}");
    }
}
