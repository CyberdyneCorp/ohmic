use std::f64::consts::TAU;

use num_complex::Complex64;
use ohmic_base::SimError;
use ohmic_device::{AnalysisSpec, FrequencySweep, InducedNoise, SweepScale};
use ohmic_results::{Quantity, Table};

use crate::devices::{BOLTZMANN, VT, Wave};
use crate::net::{Net, assert_close, column, decades};
use crate::op::diode_voltage;

fn response(table: &Table, name: &str) -> Vec<Complex64> {
    column(table, name).chunks(2).map(|pair| Complex64::new(pair[0], pair[1])).collect()
}

#[test]
fn a_series_rlc_matches_its_transfer_function() {
    let (r, l, c) = (50.0, 1e-3, 1e-9);
    let mut net = Net::default();
    net.voltage("v1", ["in", "0"], 0.0, Wave::Constant)
        .resistor("r1", ["in", "a"], r)
        .inductor("l1", ["a", "out"], l, None)
        .capacitor("c1", ["out", "0"], c);
    let table = net.table(&AnalysisSpec::Ac(decades(20, 1e3, 1e7)));
    assert!(table.info.complex);
    assert_eq!(table.info.variables[0].name, "frequency");
    assert_eq!(table.info.variables[0].quantity, Quantity::Frequency);
    let frequencies = response(&table, "frequency");
    assert_eq!(frequencies.len(), 81);
    assert_eq!(frequencies[80], Complex64::new(1e7, 0.0));
    let currents = response(&table, "i(v1)");
    for (k, (frequency, output)) in frequencies.iter().zip(response(&table, "v(out)")).enumerate() {
        let s = Complex64::new(0.0, TAU * frequency.re);
        let expected = 1.0 / (1.0 + s * r * c + s * s * l * c);
        assert!((output - expected).norm() < 1e-9 * expected.norm(), "{frequency}");
        assert!((currents[k] + s * c * expected).norm() < 1e-9 * (s * c * expected).norm());
    }
}

#[test]
fn a_diode_is_linearised_at_its_operating_point() {
    let transit = 1e-9;
    let mut net = Net::default();
    net.options.reltol = 1e-6;
    net.voltage("v1", ["in", "0"], 5.0, Wave::Constant).resistor("r1", ["in", "a"], 1e3).diode(
        ["a", "0"],
        transit,
        true,
    );
    let table = net.table(&AnalysisSpec::Ac(decades(1, 1e3, 1e9)));
    let conductance = 1e-14 * (diode_voltage(5.0, 1e3) / VT).exp() / VT;
    for (frequency, output) in response(&table, "frequency").iter().zip(response(&table, "v(a)")) {
        let admittance = conductance * Complex64::new(1.0, TAU * frequency.re * transit);
        let expected = 1.0 / (1.0 + 1e3 * admittance);
        assert!((output - expected).norm() < 1e-8 * expected.norm(), "{output} {expected}");
    }
}

#[test]
fn a_singular_frequency_names_the_node() {
    // An inductor in series with a capacitor to nowhere: at 0 Hz the node
    // between the capacitors floats, though the operating point exists.
    let mut net = Net::default();
    net.voltage("v1", ["1", "0"], 1.0, Wave::Constant)
        .capacitor("c1", ["1", "mid"], 1e-9)
        .capacitor("c2", ["mid", "0"], 1e-9);
    let sweep = FrequencySweep { scale: SweepScale::Linear, points: 3, start: 0.0, stop: 1e3 };
    match net.run(&AnalysisSpec::Ac(sweep)).result {
        Err(SimError::Singular { unknown }) => assert_eq!(unknown, "mid"),
        other => panic!("{other:?}"),
    }
}

fn noise(net: &mut Net, source: &str, output: [&str; 2]) -> AnalysisSpec {
    let output = net.nodes(output);
    AnalysisSpec::Noise {
        output,
        source: source.to_owned(),
        sweep: decades(5, 1.0, 1e8),
        summary: None,
    }
}

const KELVIN: f64 = 300.15;

#[test]
fn a_filtered_divider_has_the_noise_of_its_thevenin_resistance() {
    let (r1, r2, c) = (1e3, 3e3, 1e-9);
    let mut net = Net::default();
    net.voltage("v1", ["in", "0"], 0.0, Wave::Constant)
        .resistor("r1", ["in", "out"], r1)
        .resistor("r2", ["out", "0"], r2)
        .capacitor("c1", ["out", "0"], c);
    let spec = noise(&mut net, "v1", ["out", "0"]);
    let table = net.table(&spec);
    let names: Vec<_> = table.info.variables.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(names, ["frequency", "onoise_spectrum", "inoise_spectrum"]);
    let parallel = r1 * r2 / (r1 + r2);
    let at_input = (4.0 * BOLTZMANN * KELVIN * parallel).sqrt() / (r2 / (r1 + r2));
    for k in 0..table.columns[0].len() {
        let corner = TAU * table.columns[0][k] * parallel * c;
        let expected = (4.0 * BOLTZMANN * KELVIN * parallel / (1.0 + corner * corner)).sqrt();
        assert_close(table.columns[1][k], expected, 1e-12);
        // The filter acts on signal and noise alike.
        assert_close(table.columns[2][k], at_input, 1e-12);
    }
}

#[test]
fn a_current_input_is_referred_with_unit_gain_whatever_its_ac_value() {
    for ac in [0.0, 1.0, 5.0] {
        let mut net = Net::default();
        let mut resistor = net.make_resistor("r1", ["a", "b"], 2e3);
        resistor.flicker = 1e-20;
        net.add(resistor).resistor("r2", ["b", "0"], 1e3).current("i1", ["b", "a"], 1e-3, ac);
        let spec = noise(&mut net, "i1", ["a", "b"]);
        let table = net.table(&spec);
        for k in 0..table.columns[0].len() {
            let density = 4.0 * BOLTZMANN * KELVIN / 2e3 + 1e-20 / table.columns[0][k];
            assert_close(table.columns[1][k], 2e3 * density.sqrt(), 1e-12);
            assert_close(table.columns[2][k], density.sqrt(), 1e-12);
        }
    }
}

#[test]
fn an_induced_current_adds_to_the_output_with_its_phase() {
    let (ra, rb, c, delay, white) = (1e3, 2e3, 1e-9, 3e-7, 5e-23);
    let mut net = Net::default();
    let [to, from] = net.nodes(["b", "0"]);
    let mut resistor = net.make_resistor("ra", ["a", "0"], ra);
    resistor.induced = Some(InducedNoise { from, to, beside: None, white, delay });
    net.add(resistor).resistor("rb", ["b", "0"], rb).capacitor("c1", ["b", "0"], c).current(
        "i1",
        ["0", "a"],
        0.0,
        1.0,
    );
    let thermal = |resistance: f64| 4.0 * BOLTZMANN * KELVIN / resistance;
    let spec = noise(&mut net, "i1", ["a", "b"]);
    let table = net.table(&spec);
    for (hertz, density) in table.columns[0].iter().zip(&table.columns[1]) {
        let omega = TAU * hertz;
        let load = rb / Complex64::new(1.0, omega * rb * c);
        let x = omega * delay;
        let induced = Complex64::new(0.0, (white * x * x / (1.0 + x * x)).sqrt());
        // The noise of a resistor flows from its first node to its second.
        let first = -ra * thermal(ra).sqrt() - load * induced;
        let expected = first.norm_sqr() + load.norm_sqr() * thermal(rb);
        assert_close(*density, expected.sqrt(), 1e-12);
    }
}

#[test]
fn a_part_of_an_induced_current_can_leave_another_node() {
    let (share, white, delay) = (0.3, 5e-23, 3e-7);
    let mut net = Net::default();
    let [to, from, other] = net.nodes(["b", "0", "c"]);
    let mut resistor = net.make_resistor("ra", ["a", "0"], 1e3);
    let beside = Some((other, share));
    resistor.induced = Some(InducedNoise { from, to, beside, white, delay });
    net.add(resistor).resistor("rb", ["b", "0"], 2e3).resistor("rc", ["c", "0"], 5e3).current(
        "i1",
        ["0", "a"],
        0.0,
        1.0,
    );
    let thermal = |resistance: f64| 4.0 * BOLTZMANN * KELVIN / resistance;
    let spec = noise(&mut net, "i1", ["b", "c"]);
    let table = net.table(&spec);
    for (hertz, density) in table.columns[0].iter().zip(&table.columns[1]) {
        let x = TAU * hertz * delay;
        let induced = white * x * x / (1.0 + x * x) * (2e3 + share * 5e3).powi(2);
        let expected = induced + thermal(2e3) * 4e6 + thermal(5e3) * 25e6;
        assert_close(*density, expected.sqrt(), 1e-12);
    }
}

#[test]
fn totals_are_the_integral_of_the_densities() {
    // White noise alone behind a filter: kT/C at the output, and 4kTR times
    // the bandwidth at the input, whatever the gain does in between.
    let (r, c, bandwidth) = (1e3, 1e-9, 1e9);
    let mut net = Net::default();
    net.voltage("v1", ["in", "0"], 0.0, Wave::Constant).resistor("r1", ["in", "out"], r).capacitor(
        "c1",
        ["out", "0"],
        c,
    );
    let output = net.nodes(["out", "0"]);
    let spec =
        |sweep| AnalysisSpec::Noise { output, source: "v1".to_owned(), sweep, summary: None };
    let totals = net.run(&spec(decades(100, 1.0, bandwidth))).integrated.unwrap();
    assert_eq!(totals.info.analysis, "integrated noise");
    let kinds: Vec<_> = totals.info.variables.iter().map(|v| (&*v.name, v.quantity)).collect();
    assert_eq!(kinds, [("onoise_total", Quantity::Voltage), ("inoise_total", Quantity::Voltage)]);
    let corner = 1.0 / (TAU * r * c);
    let missed = 1.0 - 2.0 / std::f64::consts::PI * (corner / bandwidth);
    let power = BOLTZMANN * KELVIN / c * missed;
    assert_close(totals.columns[0][0], power.sqrt(), 2e-5);
    let at_input = 4.0 * BOLTZMANN * KELVIN * r * (bandwidth - 1.0);
    assert_close(totals.columns[1][0], at_input.sqrt(), 1e-9);
    // A single frequency covers no band.
    assert!(net.run(&spec(decades(1, 1e3, 1e3))).integrated.is_none());
}

#[test]
fn flicker_and_white_noise_add_up_exactly_on_a_coarse_grid() {
    let mut net = Net::default();
    let mut resistor = net.make_resistor("r1", ["a", "0"], 2e3);
    resistor.flicker = 1e-20;
    net.add(resistor).current("i1", ["0", "a"], 1e-3, 0.0);
    let output = net.nodes(["a", "0"]);
    let sweep = decades(1, 1.0, 1e5);
    let spec = AnalysisSpec::Noise { output, source: "i1".to_owned(), sweep, summary: None };
    let totals = net.run(&spec).integrated.unwrap();
    assert_eq!(totals.info.variables[1].quantity, Quantity::Current);
    let power = 4.0 * BOLTZMANN * KELVIN / 2e3 * (1e5 - 1.0) + 1e-20 * 1e5f64.ln();
    assert_close(totals.columns[1][0], power.sqrt(), 1e-12);
    assert_close(totals.columns[0][0], 2e3 * power.sqrt(), 1e-12);
}

#[test]
fn bad_noise_requests_are_rejected() {
    let mut net = Net::default();
    net.resistor("r1", ["a", "0"], 1e3).current("i1", ["0", "a"], 0.0, 1.0);
    for (source, output) in [("r1", ["a", "0"]), ("v9", ["a", "0"]), ("i1", ["a", "a"])] {
        let spec = noise(&mut net, source, output);
        assert!(matches!(net.run(&spec).result, Err(SimError::Request(_))), "{source}");
    }
}
