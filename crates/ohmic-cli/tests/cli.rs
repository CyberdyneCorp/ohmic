//! Runs the finished program: exit codes, streams, formats, the examples and
//! the netlists in the guide.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The outcome of one run of `ohmic`.
struct Ran {
    code: i32,
    stdout: String,
    stderr: String,
}

impl From<Output> for Ran {
    fn from(output: Output) -> Self {
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        Self {
            code: output.status.code().unwrap(),
            stdout: text(&output.stdout),
            stderr: text(&output.stderr),
        }
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn ohmic(args: &[&str]) -> Ran {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ohmic"));
    command.current_dir(root()).args(args).stdin(Stdio::null()).output().unwrap().into()
}

/// Runs `ohmic` with a netlist on standard input.
fn with_deck(args: &[&str], deck: &str) -> Ran {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ohmic"))
        .current_dir(root())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(deck.as_bytes()).unwrap();
    child.wait_with_output().unwrap().into()
}

/// A file in the scratch folder of the test run.
fn scratch(name: &str) -> String {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join(name).display().to_string()
}

/// The number that follows `"key":` in a JSON summary.
fn number_after(json: &str, key: &str) -> f64 {
    let start = json.find(key).unwrap_or_else(|| panic!("no {key} in {json}")) + key.len();
    let end = json[start..].find([',', '}']).unwrap() + start;
    json[start..end].parse().unwrap()
}

fn measured(json: &str, name: &str) -> f64 {
    number_after(json, &format!("\"name\":\"{name}\",\"value\":"))
}

fn close(name: &str, value: f64, expected: f64, relative: f64) {
    let error = (value / expected - 1.0).abs();
    assert!(error <= relative, "{name}: {value:e} instead of {expected:e}, error {error:e}");
}

const DIVIDER: &str = "divider\n.param r=1k\nV1 in 0 10\nR1 in out {r}\nR2 out 0 1k\n.op\n.end\n";

#[test]
fn examples_of_foundry_and_compound_transistors_give_the_results_they_state() {
    examples_give(&[
        // ngspice: 555.297 uA, 537.669 uA, 937.606 uA and 591.756 uA.
        ("soi_kink", "floating_low", 555.297e-6, 1e-5),
        ("soi_kink", "contacted_low", 537.669e-6, 1e-5),
        ("soi_kink", "floating", 937.606e-6, 1e-5),
        ("soi_kink", "contacted", 591.756e-6, 1e-5),
        // ngspice: 0.571753 V, 6.51472 (16.2779 dB), 15.0502 ps and 16.3236 ps.
        ("hisim2_inverter", "vm", 0.571_753, 1e-4),
        ("hisim2_inverter", "gain", 16.2779, 1e-3),
        ("hisim2_inverter", "tphl", 15.0502e-12, 2e-3),
        ("hisim2_inverter", "tplh", 16.3236e-12, 2e-3),
        // ngspice: 0.596339 V, 22.3689 dB, 3.22099 ns and 3.65500 ns.
        ("hisimhv_switch", "von", 0.596_339, 1e-5),
        ("hisimhv_switch", "gain", 22.3689, 1e-5),
        ("hisimhv_switch", "fall", 3.220_99e-9, 1e-3),
        ("hisimhv_switch", "rise", 3.655e-9, 1e-3),
        // ngspice: 1.916093, 26.19023 and 6.228638.
        ("hicum_speed", "gain_low", 1.916_09, 1e-4),
        ("hicum_speed", "gain_best", 26.1902, 1e-4),
        ("hicum_speed", "gain_high", 6.228_64, 1e-4),
        // ngspice: 0.794506 V, 0.142566 V, 0.548711 V, 88.5659 ps and 19.3922 ps.
        ("hfet_logic", "high", 0.794_506, 1e-5),
        ("hfet_logic", "low", 0.142_566, 1e-5),
        ("hfet_logic", "vm", 0.548_711, 2e-4),
        ("hfet_logic", "fall", 88.5659e-12, 1e-3),
        ("hfet_logic", "rise", 19.3922e-12, 1e-3),
        // ngspice: 2.32243 V, 253.562 ps and 259.507 ps.
        ("bsim2_inverter", "vm", 2.322_43, 1e-4),
        ("bsim2_inverter", "tphl", 253.562e-12, 1e-4),
        ("bsim2_inverter", "tplh", 259.507e-12, 1e-4),
    ]);
}

/// The values each example states in its comments.
#[test]
fn periodic_examples_give_the_results_they_state() {
    examples_give(&[
        // Transient analyses of ngspice 47 until the circuits have settled:
        // 10.5390 V, 1.32377 V, 11.2095 MHz, 4.47294 V and 3.95126 V.
        ("periodic/slow_bias", "swing", 10.539, 1e-4),
        ("periodic/slow_bias", "swing_hb", 10.539, 1e-4),
        ("periodic/slow_bias", "emitter", 1.32377, 1e-5),
        ("periodic/slow_bias", "steady", 1.0, 0.0),
        ("periodic/tuned_oscillator", "f", 11.2095e6, 2e-5),
        ("periodic/tuned_oscillator", "f_hb", 11.2095e6, 2e-5),
        ("periodic/tuned_oscillator", "swing", 4.47294, 1e-3),
        ("periodic/tuned_oscillator", "swing_hb", 4.47294, 1e-3),
        ("periodic/compression", "fund", 3.95126, 1e-4),
        ("periodic/mixer", "if", 8.223e-3, 2e-3),
        // Theory: k T / (R C^2 V^2 (2 pi f)^2), and k T / C held for half a period.
        ("periodic/phase_noise", "l1k", -131.038, 1e-4),
        ("periodic/sampled_noise", "low", 45.80e-9, 2e-3),
        ("periodic/sampled_noise", "total", 62.06e-6, 5e-3),
        ("periodic/iq_modulator", "first", 1.0, 1e-3),
        ("periodic/iq_modulator", "turned", std::f64::consts::FRAC_PI_2, 1e-3),
        // The first is that of `mixer`, the second half of the change of the carrier in `.hb`.
        ("periodic/conversion_gain", "gain", 8.223e-3 / 20e-3, 2e-3),
        ("periodic/conversion_gain", "back", 8.223e-3 / 20e-3, 2e-3),
        ("periodic/supply_ripple", "slow", 0.32182, 1e-3),
    ]);
}

#[test]
fn examples_give_the_results_they_state() {
    examples_give(&[
        ("rc_step", "vtau", 0.632_120_6, 1e-3),
        ("rc_step", "thalf", 693.147e-6, 1e-3),
        ("rc_step", "trise", 2.197_22e-3, 1e-3),
        ("rlc_resonance", "peak", 31.6267, 1e-4),
        // ngspice: 9.2246 V, 1.5011 V, 43.2005 dB and 25.42 ps for both delays.
        ("rectifier", "vpeak", 9.2246, 2e-3),
        ("rectifier", "ripple", 1.5011, 5e-3),
        ("common_emitter", "gain_db", 43.2005, 1e-3),
        ("cmos_inverter", "vm", 0.9, 1e-4),
        ("cmos_inverter", "tphl", 25.4216e-12, 1e-3),
        ("cmos_inverter", "tplh", 25.4216e-12, 1e-3),
        // ngspice: 197.687 ps and 228.678 ps, and 3.88565 dB.
        ("level3_inverter", "tphl", 197.687e-12, 1e-4),
        ("level3_inverter", "tplh", 228.678e-12, 1e-4),
        ("amplifiers/mesfet_common_source", "gain", 3.885_65, 1e-5),
        // ngspice: 0.287587 V, 32.32 ns and 32.0119 degrees.
        ("power_switch", "von", 0.287_587, 1e-4),
        ("power_switch", "fall", 32.32e-9, 5e-3),
        ("power_switch", "warm", 32.0119, 1e-3),
        // Half of the energy that charges a capacitor to 48 V, whatever the speed.
        ("hot_swap", "heat", 0.5 * 1e-3 * 48.0 * 48.0, 5e-4),
        ("hot_swap", "stress", 36.2, 1e-2),
        ("microstrip_coupler", "through", -3.0695, 1e-3),
        ("microstrip_coupler", "coupled", -3.0672, 1e-3),
        ("line_reflections", "peak", 5.0 / 3.0, 1e-4),
        ("line_reflections", "dip", 5.0 / 9.0, 2e-4),
        ("line_reflections", "delay", 1e-9, 1e-5),
        ("crosstalk", "near_end", 25.126e-3, 1e-3),
        ("crosstalk", "far_end", -112.753e-3, 1e-3),
        // -12.36 dB for small losses. The impedance is not quite 50 ohms.
        ("lossy_trace", "loss_5g", -12.4498, 1e-3),
        ("lossy_trace", "one_bit", 0.2417, 3e-3),
        // The first terms of the series for an open line, and 1 / cosh.
        ("rc_line", "t50", 378.748e-12, 5e-4),
        ("rc_line", "t90", 1.031_105e-9, 5e-4),
        ("rc_line", "t50_sections", 378.748e-12, 1e-3),
        ("rc_line", "corner", 387.126e6, 2e-4),
        ("monte_carlo_filter", "gain", std::f64::consts::FRAC_1_SQRT_2, 1e-6),
        ("filter_ports", "corner", -3.0103, 1e-5),
        ("filter_ports", "octave", -18.1286, 1e-5),
        ("filter_poles", "radius", 628.319e6, 1e-5),
        ("loop_gain", "margin", 23.8768, 1e-4),
        ("loop_gain", "gain", 4.016_54, 1e-4),
        ("noise", "density", 4.0713e-9, 1e-4),
        ("noise", "total", 2.0357e-6, 1e-3),
        ("mixed_oscillator", "period", 146.0846e-9, 2e-4),
        ("mixed_oscillator", "halved", 292.1691e-9, 2e-4),
        // -6.99946 dB with the Bessel functions, before the table was rounded.
        ("dialects/hspice_line_table", "loss_1g", -6.9995, 1e-4),
        ("dialects/hspice_line_table", "at_last", 0.93594, 5e-4),
        ("dialects/pspice_counter", "width", 104e-9, 5e-4),
        ("dialects/pspice_counter", "mean", 1.3, 5e-4),
        ("dialects/pspice_igbt_clamp", "ipeak", 9.9, 2e-3),
        ("dialects/pspice_igbt_clamp", "decay", (-1.0_f64).exp(), 2e-3),
        ("dialects/pspice_gaas_amplifier", "gain", 7.563, 1e-3),
        ("dialects/pspice_gaas_amplifier", "corner", 4.604e9, 1e-3),
        ("dialects/pspice_waveform", "period", 10e-6, 1e-4),
        ("dialects/pspice_waveform", "swing", 4.6875, 1e-4),
        ("dialects/pspice_waveform", "mean", 2.5, 1e-3),
        ("dialects/pspice_waveform", "wave", 4.49, 5e-3),
        // The values that ngspice 47 prints.
        ("bsim3_inverter", "tphl", 136.362e-12, 1e-3),
        ("bsim3_inverter", "tplh", 109.114e-12, 1e-3),
        ("bsim4_inverter", "tphl", 23.3649e-12, 1e-3),
        ("bsim4_inverter", "tplh", 24.0849e-12, 1e-3),
        ("binned_transistor", "id1", -1.519_73e-3, 1e-5),
        ("binned_transistor", "id2", -694.698e-6, 1e-5),
        ("binned_transistor", "id3", -683.154e-6, 1e-5),
        ("oscillators/bsim3_ring", "period", 666.967e-12, 1e-4),
        ("oscillators/bsim4_ring", "period", 188.004e-12, 1e-4),
        ("oscillators/hisim2_ring", "period", 108.119e-12, 1e-4),
        // ngspice: 0.96059 V and 0.31692 V; 2.5107 V.
        ("envelope_detector", "high", 0.960_59, 1e-3),
        ("envelope_detector", "low", 0.316_92, 1e-3),
        ("saturating_transformer", "vpeak", 2.5107, 2e-3),
        ("saturating_choke", "current", 3.1148, 1e-4),
        ("saturating_choke", "energy", 2.4625e-3, 1e-4),
    ]);
}

#[test]
fn examples_with_chips_give_the_results_they_state() {
    examples_give(&[
        ("ibis/tables_or_transistors", "more", 20.4543e-3, 0.02),
        ("ibis/tables_or_transistors", "less", -28.3139e-3, 0.02),
        ("ibis/tables_or_transistors", "swing", 5.81168, 1e-3),
        ("ibis/board_line", "peak1", 4.04529, 1e-3),
        ("ibis/board_line", "peak2", 3.43703, 1e-3),
        ("ibis/pair_line", "opening", 0.2945, 0.02),
        ("ibis/pair_line", "middle", 1.0829, 1e-3),
    ]);
}

#[test]
fn examples_of_transistor_models_give_the_results_they_state() {
    examples_give(&[
        // ngspice: 80.1532 mA, 16.4845 mA, 95.3471 mA and 66.8483 mA.
        ("quasi_saturation", "plain_low", 80.1532e-3, 1e-5),
        ("quasi_saturation", "epi_low", 16.4845e-3, 1e-5),
        ("quasi_saturation", "plain_high", 95.3471e-3, 1e-5),
        ("quasi_saturation", "epi_high", 66.8483e-3, 1e-5),
        // By hand: (2000 V - v) / 2 ohm = 1 mA ((v - 0.05 i) / 430 V)^30.
        ("varistor", "clamp", 704.114, 1e-4),
        ("varistor", "through", -647.943, 1e-5),
        // By hand: the control voltage times 12 V * 2 / 2.01.
        ("pulse_modulator", "low", 3.283_582, 1e-4),
        ("pulse_modulator", "high", 5.970_149, 1e-4),
        // By hand: 50 / 110, 10 MHz, and 10 MHz sqrt(1 + 20 fF / 5 pF).
        ("crystal", "passes", 0.454_545, 1e-4),
        ("crystal", "series", 1.0e7, 1e-6),
        ("crystal", "parallel", 1.001_998e7, 3e-6),
        // The code of 2.5 V + 2 V sin(2 pi 20 kHz 12.0505 us) is 230, and 5 V * 230 / 256.
        ("mixed_converter", "sampled", 4.492_187_5, 1e-6),
        // The mean of 64 values that are 1 or -1, for an input with a mean of 0.499 V.
        ("sigma_delta", "numbers", 0.5, 1e-9),
        ("sigma_delta", "circuit", 0.468_75, 1e-3),
        // 0.5^1.2, and ngspice: 609.731 ps and 620.338 ps.
        ("power_law_inverter", "share", 0.435_275, 1e-5),
        ("power_law_inverter", "tphl", 609.731e-12, 1e-4),
        ("power_law_inverter", "tplh", 620.338e-12, 1e-4),
        // ngspice with CIDER: 0.998805 V, 114.209 mA, 557.410 pC and 3.01878 ns.
        ("doped_diode", "forward", 0.998_805, 1e-4),
        ("doped_diode", "backward", 114.209e-3, 1e-4),
        // ngspice and Ohmic agree on this with reltol=1e-5.
        ("doped_diode", "stored", 557.856e-12, 2.5e-3),
        ("doped_diode", "recovery", 3.018_78e-9, 5e-3),
        // ngspice 47 with CIDER, which gives 0.98391, 81.219 and 9.3842.
        ("doped_transistor", "decades", 0.983_903, 1e-4),
        ("doped_transistor", "gain", 81.2265, 1e-4),
        ("doped_transistor", "full", 9.379_16, 1e-4),
        // ngspice 47 with CIDER: 84.6070 mV and 151.486 uA.
        ("doped_mosfet", "swing", 84.607e-3, 1e-4),
        ("doped_mosfet", "on2", -151.486e-6, 1e-3),
        // ngspice with tight tolerances: 10.9628 K, 4.37528 mA and 3.29072 mA.
        ("hot_bipolar", "rise", 10.9628, 1e-4),
        ("hot_bipolar", "warm", 4.375_28e-3, 1e-4),
        ("hot_bipolar", "cold", 3.290_72e-3, 1e-4),
        // ngspice computes both curves within 3e-5 of these.
        ("drain_lag", "before", -14.9726e-3, 1e-3),
        ("drain_lag", "after", -15.8362e-3, 1e-3),
        ("drain_lag", "later", -17.8887e-3, 1e-3),
        ("drain_lag", "slow", -1.689_87e-3, 1e-3),
        ("drain_lag", "fast", -0.753_672e-3, 1e-3),
    ]);
}

/// Checks measurements of examples: the deck, the name, the value and the largest
/// relative error. Runs each deck once, a few at a time.
#[track_caller]
fn examples_give(expected: &[(&str, &str, f64, f64)]) {
    let mut decks: Vec<&str> = expected.iter().map(|&(deck, ..)| deck).collect();
    decks.dedup();
    let next = AtomicUsize::new(0);
    let work = || {
        let ours = std::iter::from_fn(|| decks.get(next.fetch_add(1, Ordering::Relaxed)));
        let run = |deck: &&str| {
            (
                deck.to_string(),
                ohmic(&["run", &format!("examples/{deck}.cir"), "--json", "--strict"]),
            )
        };
        ours.map(run).collect::<Vec<_>>()
    };
    let ran: HashMap<String, Ran> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..4).map(|_| scope.spawn(work)).collect();
        threads.into_iter().flat_map(|thread| thread.join().unwrap()).collect()
    });
    for &(deck, name, value, relative) in expected {
        let ran = &ran[deck];
        assert_eq!(ran.code, 0, "{deck}: {}", ran.stderr);
        close(name, measured(&ran.stdout, name), value, relative);
    }
}

#[test]
fn the_distortion_example_gives_the_ratios_of_bessel_functions() {
    let ran = ohmic(&["run", "examples/distortion.cir", "--json", "--strict"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    // sqrt(I2^2 + I3^2) / I1 of 5 mV over the thermal voltage.
    close("thd", number_after(&ran.stdout, "\"thd_percent\":"), 4.8278, 1e-4);
}

#[test]
fn a_script_follows_an_oscillator_with_shooting() {
    let ran = ohmic(&["run", "examples/script_tuning.cir", "--strict"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    // Lines such as `C = 100p gives 1.12095E+07 Hz and 2.23681 V`.
    let word = |line: &str| line.split(' ').nth(4).unwrap().parse().unwrap();
    let found: Vec<f64> = ran.stdout.lines().map(word).collect();
    assert_eq!(found.len(), 4, "{}", ran.stdout);
    for (found, expected) in found.iter().zip([11.2095e6, 9.1646e6, 7.9421e6, 6.4890e6]) {
        close("frequency", *found, expected, 2e-5);
    }
}

/// Every table of both methods, by the name of its analysis, with what the
/// netlist prints.
#[test]
fn periodic_steady_states_go_to_raw_files() {
    let path = scratch("periodic.raw");
    let ran = ohmic(&["run", "examples/periodic/slow_bias.cir", "-o", &path]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    let plots = ohmic_results::read_raw(&std::fs::read(&path).unwrap()[..]).unwrap();
    let names: Vec<&str> = plots.iter().map(|plot| plot.table.info.analysis).collect();
    assert_eq!(names, ["pss", "pssfreq", "pssinfo", "hb", "hbtime", "hberror"]);
    for plot in &plots {
        let table = &plot.table;
        let has_scale = table.info.has_scale();
        assert_eq!(table.rows() == 1, !has_scale, "{}", table.info.analysis);
        assert_eq!(table.info.variables.len() == 3, has_scale, "{}", table.info.analysis);
    }
    let ran = ohmic(&["run", "examples/periodic/slow_bias.cir", "-a", "hb", "-f", "csv"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(ran.stdout.starts_with("frequency,re(v(c)),im(v(c)),"), "{}", &ran.stdout[..80]);
}

/// Both tables of `.loadpull`, and a measurement of each.
#[test]
fn a_load_pull_goes_to_files_and_measurements() {
    let deck = scratch("pull.cir");
    let netlist = "pull\nV1 in 0 portnum 1 z0 50 pwr 10m freq 1g\nR1 in 0 50\nE1 s 0 in 0 4\n\
                   Rs s out 30\nV2 out 0 portnum 2 z0 50\n\
                   .loadpull V2 V1 rect 5 -0.8 0 3 -0.2 0.2 fund=1g harmonics=2\n\
                   .print loadpull pout\n.meas loadpull top max pout\n\
                   .meas loadpullinfo best find pout_r\n.end\n";
    std::fs::write(&deck, netlist).unwrap();
    let path = scratch("pull.raw");
    let ran = ohmic(&["run", &deck, "-o", &path, "--strict"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    let plots = ohmic_results::read_raw(&std::fs::read(&path).unwrap()[..]).unwrap();
    let found: Vec<(&str, usize)> =
        plots.iter().map(|plot| (plot.table.info.analysis, plot.table.rows())).collect();
    assert_eq!(found, [("loadpull", 15), ("loadpullinfo", 1)]);
    assert!(plots[0].table.info.has_scale() && !plots[1].table.info.has_scale());
    let word = |name: &str| {
        let line = ran.stdout.lines().find(|line| line.trim_start().starts_with(name)).unwrap();
        line.split_whitespace().last().unwrap().to_owned()
    };
    // 1 V at the input, 4 times that behind 30 ohms, but not on the grid.
    assert!(word("top").starts_with("33.") && word("top").ends_with('m'), "{}", ran.stdout);
    close("best load", word("best").parse().unwrap(), 30.0, 0.01);
    let ran = ohmic(&["run", &deck, "-a", "loadpull", "-f", "csv"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
}

/// Ten harmonics cannot show a pulse of half a percent of the period.
#[test]
fn a_poor_harmonic_balance_has_a_warning() {
    let deck = "t\nV1 a 0 pulse(0 5 0 10n 10n 0.5u 100u)\nR1 a 0 1k\n.hb 10k 10\n.end\n";
    let ran = with_deck(&["run", "-"], deck);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(
        ran.stderr.contains("warning: hb: the harmonics asked for hold less"),
        "{}",
        ran.stderr
    );
}

#[test]
fn the_divider_prints_its_operating_point_as_a_table() {
    let ran = ohmic(&["run", "examples/divider.cir"]);
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    assert_eq!(ran.stdout, "Operating point\n  v(in)    12 V\n  i(vin)  -4 mA\n  v(out)    4 V\n");
}

#[test]
fn decibels_and_angles_keep_their_sign_in_the_table() {
    let deck =
        "t\nV1 a 0 ac 1\nR1 a b 9k\nR2 b 0 1k\n.ac lin 1 1 1\n.print ac db(v(b)/v(a)) vdb(b)\n";
    let ran = with_deck(&["run", "-"], deck);
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    assert!(ran.stdout.contains("db(v(b)/v(a))      -20      -20   -20"), "{}", ran.stdout);
    assert!(ran.stdout.contains("vdb(b)             -20      -20   -20"), "{}", ran.stdout);
}

#[test]
fn overrides_change_the_result_and_unknown_names_are_errors() {
    let ran = with_deck(&["run", "-", "--json", "--param", "R=3k"], DIVIDER);
    close("v(out)", number_after(&ran.stdout, "\"v(out)\":"), 2.5, 1e-9);
    let ran = with_deck(&["run", "-", "--param", "rr=3k"], DIVIDER);
    assert_eq!((ran.code, ran.stdout.as_str()), (2, ""));
    assert!(ran.stderr.contains("rr"), "{}", ran.stderr);
    let ran = with_deck(&["sweep", "-", "--param", "rr=1,2"], DIVIDER);
    assert_eq!(ran.code, 2);
    assert!(ran.stderr.contains("`rr`"), "{}", ran.stderr);
}

#[test]
fn netlist_errors_point_at_the_source() {
    let ran = with_deck(&["run", "-"], "title\nV1 a 0 1\nR1 a 0 1kk5\n.op\n.end\n");
    assert_eq!((ran.code, ran.stdout.as_str()), (2, ""));
    assert!(ran.stderr.starts_with("error[E"), "{}", ran.stderr);
    assert!(ran.stderr.contains("--> <stdin>:3:8\n"), "{}", ran.stderr);
    assert!(ran.stderr.contains("3 | R1 a 0 1kk5\n  |        ^^^^\n"), "{}", ran.stderr);
    assert!(!ran.stderr.contains('\x1b'), "no colour outside a terminal");
}

#[test]
fn json_reports_netlist_errors_too() {
    let ran = with_deck(&["run", "-", "--json"], "title\nR1 a 0 1kk5\n.op\n.end\n");
    assert_eq!(ran.code, 2);
    assert!(ran.stdout.contains("\"severity\":\"error\""), "{}", ran.stdout);
    assert!(ran.stdout.contains("\"line\":2,\"column\":8"), "{}", ran.stdout);
    assert!(ran.stdout.contains("\"status\":\"invalid\""), "{}", ran.stdout);
}

#[test]
fn a_failed_simulation_has_its_own_exit_code() {
    // Two voltage sources that disagree have no solution.
    let ran = with_deck(&["run", "-"], "clash\nV1 a 0 1\nV2 a 0 2\nR1 a 0 1\n.op\n.end\n");
    assert_eq!((ran.code, ran.stdout.as_str()), (1, ""), "{}", ran.stderr);
    assert!(ran.stderr.starts_with("error: op: "), "{}", ran.stderr);
}

#[test]
fn usage_errors_do_not_simulate() {
    let both = ["sweep", "examples/divider.cir", "--param", "r2=1k,2k", "--corner", "a:r2=1k"];
    for args in [
        &["run", "no/such/file.cir"][..],
        &["run"],
        &["run", "examples/divider.cir", "--analysis", "tran"],
        &["run", "examples/divider.cir", "-o", "result.xyz"],
        &["run", "examples/divider.cir", "--json", "--format", "csv"],
        &["sweep", "examples/divider.cir"],
        &["sweep", "examples/divider.cir", "--param", "r1=1:2"],
        &["sweep", "examples/divider.cir", "--monte-carlo", "5"],
        &both,
        &["plot", "examples/divider.cir"],
        &["tui", "examples/divider.cir"],
        &["tui"],
        &["tui", "examples/new.cir"],
        &["tui", "examples/missing/new.cir"],
        &["tui", "examples"],
    ] {
        let ran = ohmic(args);
        assert_eq!((ran.code, ran.stdout.as_str()), (2, ""), "{args:?}: {}", ran.stderr);
        assert!(ran.stderr.starts_with("error: "), "{args:?}: {}", ran.stderr);
    }
}

#[test]
fn the_netlist_is_never_overwritten() {
    let deck = scratch("precious.raw");
    std::fs::write(&deck, DIVIDER).unwrap();
    let ran = ohmic(&["run", &deck, "-o", &deck]);
    assert_eq!(ran.code, 2);
    assert_eq!(std::fs::read_to_string(&deck).unwrap(), DIVIDER);
}

#[test]
fn warnings_fail_only_with_strict() {
    let deck = DIVIDER.replace(".op", ".op\n.meas tran peak max v(out)");
    let ran = with_deck(&["check", "-"], &deck);
    assert_eq!(ran.code, 0);
    assert!(ran.stderr.contains("warning[W0901]"), "{}", ran.stderr);
    let ran = with_deck(&["check", "-", "--quiet"], &deck);
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    let ran = with_deck(&["run", "-", "--strict", "--quiet"], &deck);
    assert_eq!((ran.code, ran.stdout.as_str()), (2, ""));
    assert!(ran.stderr.contains("W0901"), "a failure is always explained: {}", ran.stderr);
}

#[test]
fn a_measurement_without_a_value_is_a_warning() {
    let deck = "t\nV1 a 0 1\nR1 a 0 1\n.tran 1m 10m\n.meas tran late when v(a)=5\n.end\n";
    let ran = with_deck(&["run", "-"], deck);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(ran.stderr.contains("warning: measurement `late`"), "{}", ran.stderr);
    assert_eq!(with_deck(&["run", "-", "--strict"], deck).code, 1);
}

#[test]
fn every_output_tells_the_runs_of_alter_apart() {
    let deck = "examples/dialects/hspice_corners.cir";
    let table = ohmic(&["run", deck]);
    assert_eq!(table.code, 0, "{}", table.stderr);
    let lines: Vec<&str> = table.stdout.lines().collect();
    assert_eq!(lines.len(), 11, "{}", table.stdout);
    assert!(lines[5].contains("slow transistors") && lines[8].contains("larger load"));
    let csv = ohmic(&["run", deck, "--format", "csv"]).stdout;
    assert_eq!(
        csv.lines().filter(|line| line.starts_with("point,alter,temper,supply,")).count(),
        1
    );
    assert!(csv.lines().last().unwrap().starts_with("9.0,2.0,125.0,1.62,"));
    let raw = ohmic(&["run", deck, "--format", "raw-ascii"]).stdout;
    let titles: Vec<&str> = raw.lines().filter(|line| line.starts_with("Title:")).collect();
    assert_eq!(titles.len(), 9);
    assert!(titles[0].ends_with("[alter=0, temper=-40, supply=1.98]"), "{}", titles[0]);
    assert!(titles[4].ends_with("[slow transistors: alter=1, temper=25, supply=1.8]"));
    let json = ohmic(&["run", deck, "--json"]).stdout;
    let point = r#""corner":"larger load","parameters":{"alter":2,"temper":25,"supply":1.8}"#;
    assert!(json.contains(point), "{json}");
}

#[test]
fn sweeps_do_not_depend_on_the_number_of_threads() {
    let sweep = |jobs: &str| {
        let ran = ohmic(&[
            "sweep",
            "examples/rc_step.cir",
            "--param",
            "r=1k:2k:100",
            "--param",
            "c=1u,2u",
            "--format",
            "csv",
            "--jobs",
            jobs,
        ]);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        ran.stdout
    };
    let serial = sweep("1");
    assert_eq!(serial.matches("point").count(), 1, "one header for the whole sweep");
    assert!(serial.starts_with("point,r,c,time,"), "{}", &serial[..60]);
    let last = serial.lines().last().unwrap();
    assert!(last.starts_with("22.0,2000.0,2e-6,0.008,"), "{last}");
    assert_eq!(serial, sweep("4"));
}

/// Large circuits use several threads in a script, too, and no more than `--jobs` says.
#[cfg(target_os = "linux")]
#[test]
fn scripts_use_as_many_threads_as_asked_for() {
    let rows: String = (0..200).map(|k| format!("M{k} d g 0 0 n w=1u l=0.1u\n")).collect();
    let deck = format!(
        "t\nVd d 0 1\nVg g 0 1\n.model n nmos level=54\n{rows}.control\nop\n\
         shell grep Threads /proc/`cut -f4 -d\" \" /proc/$$/stat`/status\n.endc\n.end\n"
    );
    let threads = |jobs: &str| -> usize {
        let ran = with_deck(&["run", "--allow-shell", "--jobs", jobs, "-"], &deck);
        let line = ran.stdout.lines().find_map(|line| line.strip_prefix("Threads:"));
        line.unwrap_or_else(|| panic!("{} {}", ran.stdout, ran.stderr)).trim().parse().unwrap()
    };
    let cores = std::thread::available_parallelism().unwrap().get();
    assert_eq!(threads("5") - threads("1"), cores.min(5) - 1);
}

#[test]
fn step_statements_run_every_point() {
    let deck = DIVIDER.replace(".op", ".op\n.step param r 1k 3k 1k");
    let ran = with_deck(&["run", "-"], &deck);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    let lines: Vec<Vec<&str>> =
        ran.stdout.lines().map(|line| line.split_whitespace().collect()).collect();
    assert_eq!(lines[1], ["point", "r", "v(in)", "i(v1)", "v(out)"]);
    assert_eq!(lines[4][..4], ["3", "3k", "10", "-2.5m"]);
    assert_eq!(lines[4][4], "2.5");
    assert_eq!(lines.len(), 5);
}

#[test]
fn one_failed_point_does_not_stop_the_others() {
    let deck = "t\n.param r=1\nV1 a 0 1\n.if (r == 2)\nV2 a 0 5\n.endif\nR1 a 0 {r}\n.op\n.end\n";
    let ran = with_deck(&["sweep", "-", "--param", "r=1:3:1"], deck);
    assert_eq!(ran.code, 1);
    assert!(ran.stderr.starts_with("error: point 2 (r=2): op: "), "{}", ran.stderr);
    let lines: Vec<Vec<&str>> =
        ran.stdout.lines().map(|line| line.split_whitespace().collect()).collect();
    assert_eq!(lines[2][..3], ["1", "1", "1"]);
    assert_eq!(lines[3][..3], ["2", "2", "-"]);
    assert_eq!(lines[4][..3], ["3", "3", "1"]);
}

#[test]
fn corners_are_named() {
    let ran = ohmic(&[
        "sweep",
        "examples/divider.cir",
        "--json",
        "--corner",
        "slow:r1=3k",
        "--corner",
        "fast:r1=1k",
    ]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    let fast = &ran.stdout[ran.stdout.find("\"corner\":\"fast\"").unwrap()..];
    close("v(out)", number_after(fast, "\"v(out)\":"), 6.0, 1e-9);
    assert!(ran.stdout.find("\"corner\":\"slow\"") < ran.stdout.find("\"corner\":\"fast\""));
}

#[test]
fn monte_carlo_spreads_as_the_linear_estimate_says() {
    let args = [
        "sweep",
        "examples/monte_carlo_filter.cir",
        "--monte-carlo",
        "500",
        "--vary",
        "r=gauss:1%",
        "--vary",
        "c=gauss:2%",
        "--seed",
    ];
    let run = |seed| ohmic(&[&args[..], &[seed]].concat());
    let ran = run("1");
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    let line: Vec<&str> = ran.stdout.lines().last().unwrap().split_whitespace().collect();
    assert_eq!(line[..2], ["gain", "500"]);
    let number = |text: &str| text.strip_suffix('m').unwrap().parse::<f64>().unwrap() * 1e-3;
    // Three standard errors: 7.9 mV / sqrt(500) for the mean, and a relative
    // 1 / sqrt(2 * 500) for the deviation.
    assert!((number(line[2]) - std::f64::consts::FRAC_1_SQRT_2).abs() < 1.1e-3, "{line:?}");
    close("deviation", number(line[3]), 7.906e-3, 0.1);
    assert_eq!(ran.stdout, run("1").stdout);
    assert_ne!(ran.stdout, run("2").stdout);
}

#[test]
fn many_saved_names_without_a_result_give_one_warning() {
    let resistors: String = (1..=9).map(|at| format!("R{at} a 0 1k\n")).collect();
    let deck =
        format!("many\nV1 a 0 1\n{resistors}.option savecurrents\n.save v(a)\n.tf v(a) V1\n");
    let ran = with_deck(&["run", "-"], &deck);
    assert_eq!(ran.stderr.matches("no analysis has the saved").count(), 1, "{}", ran.stderr);
    assert!(ran.stderr.contains("`v(a)`, `@r1[i]`, `@r2[i]`"), "{}", ran.stderr);
    assert!(ran.stderr.contains("and 5 more"), "{}", ran.stderr);
}

#[test]
fn raw_files_read_back() {
    for format in ["raw", "raw-ascii"] {
        let path = scratch(&format!("rc-{format}.raw"));
        let ran = ohmic(&["run", "examples/rc_step.cir", "-o", &path, "--format", format]);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        assert!(ran.stdout.contains("vtau"), "the text report still appears");
        let bytes = std::fs::read(&path).unwrap();
        let table = ohmic_results::read_raw(&bytes[..]).unwrap().remove(0).table;
        assert_eq!(table.info.analysis, "tran");
        let out = table.info.variables.iter().position(|v| v.name == "v(out)").unwrap();
        close("last", *table.columns[out].last().unwrap(), 1.0 - (-8.0_f64).exp(), 1e-3);
    }
}

#[test]
fn s_parameters_go_to_touchstone_files() {
    let file = scratch("filter.s2p");
    let ran = ohmic(&["run", "examples/filter_ports.cir", "-o", &file]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    let text = std::fs::read_to_string(&file).unwrap();
    let mut lines = text.lines().filter(|line| !line.starts_with('!'));
    assert_eq!(lines.next(), Some("# Hz S RI R 50"));
    let row: Vec<f64> =
        lines.nth(100).unwrap().split_whitespace().map(|word| word.parse().unwrap()).collect();
    assert_eq!(row.len(), 9);
    close("corner frequency", row[0], 1e8, 1e-12);
    close("half of the power", row[3].hypot(row[4]), std::f64::consts::FRAC_1_SQRT_2, 1e-6);

    for (deck, name, reason) in [
        ("filter_ports", "filter.s3p", "stands for 3 ports"),
        ("divider", "divider.s1p", "no results of `.sp`"),
    ] {
        let ran = ohmic(&["run", &format!("examples/{deck}.cir"), "-o", &scratch(name)]);
        assert_ne!(ran.code, 0);
        assert!(ran.stderr.contains(reason), "{}", ran.stderr);
    }

    // The results of an earlier run stay when there are too many for one file.
    let deck = "t\nV1 a 0 portnum 1 z0 50\nR1 a 0 {r}\n.param r=1\n.step param r 1 3 1\n\
                .sp lin 1 1k 1k\n.end\n";
    let file = scratch("stepped.s1p");
    std::fs::write(&file, "earlier").unwrap();
    let ran = with_deck(&["run", "-", "-o", &file], deck);
    assert_eq!(ran.code, 2, "{}", ran.stderr);
    assert!(ran.stderr.contains("one `.sp` analysis at one point"), "{}", ran.stderr);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "earlier");
}

#[test]
fn poles_appear_with_both_parts() {
    let deck = "t\nR1 a 0 1k\nC1 a 0 1n\nL1 a 0 1m\n.pz a 0 a 0 cur pol\n.end\n";
    let ran = with_deck(&["run", "-"], deck);
    // s = -5e5 +- j sqrt(1e12 - 2.5e11)
    assert!(ran.stdout.contains("pole(1)  -500k   866.025k j"), "{}", ran.stdout);
    let ran = with_deck(&["run", "-", "--json"], deck);
    close("pole", number_after(&ran.stdout, "\"im(pole(1))\":"), 0.75f64.sqrt() * 1e6, 1e-12);
}

#[test]
fn a_reader_that_stops_early_is_not_an_error() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ohmic"))
        .current_dir(root())
        .args(["run", "examples/rc_step.cir", "--format", "csv"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let ran = Ran::from(child.wait_with_output().unwrap());
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
}

#[test]
fn version_goes_to_standard_output() {
    let ran = ohmic(&["version"]);
    assert_eq!(ran.stdout, format!("ohmic {}\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn saved_names_are_checked_against_every_analysis() {
    let deck = "t\nV1 a 0 dc 1 ac 1\nR1 a 0 1\n.op\n.ac lin 2 1 2\n.save vdb(a)\n.end\n";
    let strict = ["run", "-", "--strict"];
    assert_eq!(with_deck(&strict, deck).code, 0);
    assert_eq!(with_deck(&[&strict[..], &["-a", "op"]].concat(), deck).code, 0);
    let ran = with_deck(&strict, &deck.replace(".ac lin 2 1 2\n", ""));
    assert_eq!(ran.code, 1);
    assert!(ran.stderr.contains("`vdb(a)`"), "{}", ran.stderr);
    let printed = deck.replace(".ac lin 2 1 2\n", "").replace(".save", ".print ac");
    let ran = with_deck(&strict, &printed);
    assert_eq!(ran.code, 2);
    assert!(ran.stderr.contains("needs a `.ac` analysis"), "{}", ran.stderr);
}

#[test]
fn print_selects_columns_of_its_own_analysis_only() {
    let deck = "t\nV1 a 0 dc 1 ac 1\nR1 a b 1\nR2 b 0 1\n.tran 1m 2m\n.ac lin 2 1 2\n\
                .print tran v(b)\n.print ac v(a) i(v1)\n.end\n";
    let columns = |analysis: &str| {
        let ran = with_deck(&["run", "-", "-a", analysis, "--format", "csv"], deck);
        ran.stdout.lines().next().unwrap().to_owned()
    };
    assert_eq!(columns("tran"), "time,v(b)");
    assert_eq!(columns("ac"), "frequency,re(v(a)),im(v(a)),re(i(v1)),im(i(v1))");
}

#[test]
fn harmonics_reach_the_report_and_json() {
    let deck = "t\nV1 a 0 sin(1 2 1k)\nB1 b 0 v={v(a)+0.1*v(a)^2}\nR1 b 0 1\n\
                .tran 1u 2m 0 1u\n.four 1k v(a) v(b)\n.end\n";
    let ran = with_deck(&["run", "-", "--strict"], deck);
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    assert!(ran.stdout.contains("Fourier analysis of v(b) at 1 kHz: distortion"), "{}", ran.stdout);
    let json = with_deck(&["run", "-", "--json"], deck).stdout;
    let second = &json[json.find("\"signal\":\"v(b)\"").unwrap()..];
    // b = 1 + 2s + 0.1 (1 + 4s + 4s^2) with s^2 = (1 - cos 2wt) / 2.
    close("dc", number_after(second, "\"dc\":"), 1.3, 1e-4);
    close("thd", number_after(second, "\"thd_percent\":"), 100.0 * 0.2 / 2.4, 1e-3);
    // Without a whole period there is nothing to analyse, and that is said.
    let ran = with_deck(&["run", "-"], &deck.replace("1k v(a)", "100 v(a)"));
    assert!(ran.stderr.contains(".four v(a)"), "{}", ran.stderr);
}

#[test]
fn a_stepped_source_names_the_columns_and_rows() {
    let deck = "t\nV1 a 0 1\nR1 a 0 2\n.op\n.step V1 2 4 2\n.step temp list 0 50\n.end\n";
    let ran = with_deck(&["run", "-", "--strict"], deck);
    assert!(ran.stdout.starts_with("Sweep\n  point  temper  v1  v(a)"), "{}", ran.stdout);
    let csv = with_deck(&["run", "-", "--format", "csv"], deck).stdout;
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!((lines[0], lines.len()), ("point,temper,v1,v(a),i(v1)", 5));
    assert!(lines[2].starts_with("2.0,0.0,4.0,4.0,"), "{csv}");
}

#[test]
fn ratings_in_a_model_are_a_warning() {
    let deck = "t\nV1 a 0 1\nD1 a 0 d\n.model d d(is=1f mfg=Acme rth0=5 bv_max=9)\n.op\n.end\n";
    let ran = with_deck(&["run", "-"], deck);
    assert_eq!(ran.code, 0);
    assert_eq!(ran.stderr.matches("W0601").count(), 3, "{}", ran.stderr);
    let ran = with_deck(&["run", "-"], &deck.replace("mfg", "mgf"));
    assert_eq!(ran.code, 2, "a typing error is not a rating");
}

/// Runs a netlist of the documentation. `output` holds lines of what the program prints, with every
/// error and warning, so that none goes unnoticed.
fn check_documented(deck: &str, output: &str, folder: &Path) -> Result<(), String> {
    std::fs::write(folder.join("deck.cir"), deck).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_ohmic"));
    let ran: Ran = command.current_dir(folder).args(["run", "deck.cir"]).output().unwrap().into();
    let printed: Vec<&str> = ran.stdout.lines().chain(ran.stderr.lines()).map(str::trim).collect();
    let shown: Vec<&str> = output.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    if let Some(line) = shown.iter().find(|line| !printed.contains(line)) {
        return Err(format!(
            "the program does not print `{line}`, but\n{}\n{}",
            ran.stdout, ran.stderr
        ));
    }
    let is_message = |line: &&&str| {
        ["error:", "error[", "warning:", "warning["].iter().any(|start| line.starts_with(start))
    };
    if let Some(line) = printed.iter().filter(is_message).find(|line| !shown.contains(line)) {
        return Err(format!("the text does not tell of `{line}`"));
    }
    let fails = shown.iter().any(|line| line.starts_with("error:") || line.starts_with("error["));
    // A table of ratings with a device that fails is a result, and has an exit code of its own.
    let overloaded = shown.iter().any(|line| line.ends_with("FAIL"));
    let expected = if overloaded { ran.code == 3 } else { fails == (ran.code != 0) };
    if !expected {
        return Err(format!("exit code {}", ran.code));
    }
    Ok(())
}

/// Every Markdown file below a folder.
fn markdown_files(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    let (folders, files): (Vec<PathBuf>, Vec<PathBuf>) = entries.partition(|path| path.is_dir());
    let own = files.into_iter().filter(|path| path.extension().is_some_and(|end| end == "md"));
    own.chain(folders.iter().flat_map(|folder| markdown_files(folder))).collect()
}

/// Writes the blocks that start like "```verilog file=diode.va" to a new folder.
fn write_documented_files(text: &str, folder: &Path) {
    let _ = std::fs::remove_dir_all(folder);
    std::fs::create_dir_all(folder).unwrap();
    for block in text.split("\n```").filter(|block| !block.starts_with('\n')) {
        let (first, content) = block.split_once('\n').unwrap_or_default();
        if let Some((_, name)) = first.split_once(" file=") {
            std::fs::write(folder.join(name), format!("{content}\n")).unwrap();
        }
    }
}

/// The lesson about dialects says that ngspice runs its regulator, with the same voltages. ngspice 47 stops
/// at `pi` in a parameter, and takes `limit(x, low, high)` in a source for 0.
#[test]
fn the_regulator_of_the_tutorial_is_written_for_ngspice() {
    let lesson = root().join("docs/tutorial/spice-language/dialects.md");
    let text = std::fs::read_to_string(lesson).unwrap();
    let (_, library) = text.split_once("```spice file=parts.lib\n").unwrap();
    let (library, _) = library.split_once("```").unwrap();
    for word in ["limit(", "pi*"] {
        assert!(!library.contains(word), "ngspice does not read `{word}` as Ohmic does");
    }
}

/// Every block marked `spice deck` in the documentation is a complete netlist. A block `text output`
/// right below it, or below the text that follows, shows what the program prints.
#[test]
fn netlists_in_the_documentation_work() {
    let mut decks = 0;
    let folder = PathBuf::from(scratch("documentation"));
    for path in markdown_files(&root().join("docs")) {
        let text = std::fs::read_to_string(&path).unwrap();
        write_documented_files(&text, &folder);
        for rest in text.split("```spice deck\n").skip(1) {
            let (deck, below) = rest.split_once("```").unwrap();
            let output: Vec<&str> = below
                .split("```text output\n")
                .skip(1)
                .filter_map(|block| block.split("```").next())
                .collect();
            if let Err(problem) = check_documented(deck, &output.concat(), &folder) {
                panic!("{}:\n{deck}\n{problem}", path.display());
            }
            decks += 1;
        }
    }
    assert!(decks >= 18, "only {decks} netlists found");
}

/// Runs a deck and returns one of its measurements.
fn measure(deck: &str, name: &str) -> f64 {
    let ran = with_deck(&["run", "--json", "-"], deck);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    measured(&ran.stdout, name)
}

#[test]
fn uic_starts_every_device_from_its_own_initial_condition() {
    // The capacitor starts at 2 V and decays with a time constant of 1 ms.
    let deck = "ic\nr1 a 0 1k\nc1 a 0 1u ic=2\n.options reltol=1e-6\n.tran 1u 1m uic\n\
                .meas tran half find v(a) at=0.5m\n.end\n";
    assert!((measure(deck, "half") - 2.0 * (-0.5f64).exp()).abs() < 1e-5);
    // The junction capacitance of a diode holds its 0.4 V in the same way.
    // ngspice reads this `ic` but starts from 0 V.
    let deck = "ic\nd1 c 0 dm ic=0.4\nr2 c 0 1meg\n.model dm d(is=1e-14 cjo=1n)\n\
                .tran 1u 100u uic\n.meas tran start find v(c) at=1u\n.end\n";
    // In 1 us, 0.4 uA takes about 0.3 mV from it.
    assert!((measure(deck, "start") - 0.3997).abs() < 1e-4);
}

#[test]
fn a_resistor_may_have_another_value_in_ac_analysis() {
    let deck = "ac\nv1 a 0 dc 1 ac 1\nr1 a b 1k\nr2 b 0 1k ac=3k\n.ac lin 1 1k 1k\n\
                .meas ac gain find vm(b) at=1k\n.end\n";
    assert!((measure(deck, "gain") - 0.75).abs() < 1e-12);
    let deck = "dc\nv1 a 0 1\nr1 a b 1k\nr2 b 0 1k ac=3k\n.op\n.end\n";
    let ran = with_deck(&["run", "-"], deck);
    assert!(ran.stdout.contains("500 mV"), "{}", ran.stdout);
}

#[cfg(unix)]
#[test]
fn an_interrupt_keeps_the_results_so_far() {
    let output = scratch("interrupted.csv");
    let deck = scratch("endless.cir");
    std::fs::write(&deck, "endless\nv1 a 0 sin(0 1 1meg)\nr1 a 0 1k\n.tran 1n 10\n.end\n").unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_ohmic"))
        .args(["run", "-q", "-o", &output, &deck])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(700));
    let sent = Command::new("kill").args(["-INT", &child.id().to_string()]).status().unwrap();
    assert!(sent.success());
    let ran: Ran = child.wait_with_output().unwrap().into();
    assert_eq!(ran.code, 130, "{}", ran.stderr);
    assert!(std::fs::read_to_string(&output).unwrap().lines().count() > 10);
}

/// A pipe gets whole tables, since nobody can go back in it.
#[cfg(unix)]
#[test]
fn files_written_during_the_run_are_those_of_whole_tables() {
    let ac = ".ac dec 20 1 1meg\n.save v(b) vdb(b) vp(b) i(v1)\n";
    let two = ".tran 1u 1m\n.tran 1u 2m\n.op\n.save v(a,b) v(b) i(v1) @r1[i]\n";
    let measured = ".tran 1u 2m\n.print tran v(b)\n.meas tran top max v(b)\n.four 1k v(a)\n";
    let lost = ".tran 1u 1m\n.save v(b) v(nowhere)\n";
    let failing = ".tran 1u 1m\nb1 c 0 v={ln(0.5m-time)}\nr2 c 0 1\n";
    let pipe = scratch("streamed.pipe");
    let _ = std::fs::remove_file(&pipe);
    assert!(Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    for (number, statements) in [ac, two, measured, lost, failing].into_iter().enumerate() {
        let deck = scratch(&format!("streamed{number}.cir"));
        let text = format!(
            "streamed\nv1 a 0 dc 1 ac 1 sin(0 1 1k)\nr1 a b 1k\nc1 b 0 1u\n{statements}.end\n"
        );
        std::fs::write(&deck, text).unwrap();
        for format in ["csv", "raw", "raw-ascii"] {
            let run = |output: &str| -> Ran {
                let mut command = Command::new(env!("CARGO_BIN_EXE_ohmic"));
                command.args(["run", "-q", "--format", format, "-o", output, &deck]);
                command.output().unwrap().into()
            };
            // Raw files have the date in their header.
            let undated = |bytes: Vec<u8>| -> Vec<Vec<u8>> {
                let lines = bytes.split(|byte| *byte == b'\n');
                lines.filter(|line| !line.starts_with(b"Date:")).map(<[u8]>::to_vec).collect()
            };
            let file = scratch(&format!("streamed{number}.{format}"));
            let from = pipe.clone();
            let reader = std::thread::spawn(move || std::fs::read(from).unwrap());
            let (whole, streamed) = (run(&pipe), run(&file));
            assert_eq!(streamed.code, i32::from(statements == failing), "{statements}");
            assert_eq!(streamed.code, whole.code, "{statements}");
            assert_eq!(streamed.stdout, whole.stdout, "{statements}");
            assert_eq!(streamed.stderr, whole.stderr, "{statements}");
            let written = undated(std::fs::read(&file).unwrap());
            assert!(written.len() > 1, "{format}: {statements}");
            assert!(written == undated(reader.join().unwrap()), "{format}: {statements}");
        }
    }
}

/// The currents at the ends of a line have names of their own, which `.save` and `.print` take.
#[test]
fn currents_inside_of_an_element_can_be_chosen() {
    let deck = "t\nV1 a 0 1\nT1 a 0 b 0 z0=50 td=1n\nR1 b 0 50\n.op\n.save i(t1#i1)\n.end\n";
    let ran = with_deck(&["run", "-", "--strict", "-f", "csv"], deck);
    assert_eq!((ran.code, ran.stdout.as_str()), (0, "i(t1#i1)\n0.02\n"), "{}", ran.stderr);
    let ran = with_deck(&["run", "-"], &deck.replace("#i1", "#i3"));
    assert!(ran.stderr.contains("no analysis has the saved variable `i(t1#i3)`"), "{}", ran.stderr);
}

/// A long run may not gather its values: they are in the file while it goes on.
#[cfg(unix)]
#[test]
fn a_long_run_writes_its_values_at_once() {
    let output = scratch("growing.raw");
    let deck = scratch("growing.cir");
    std::fs::write(&deck, "endless\nv1 a 0 sin(0 1 1meg)\nr1 a 0 1k\n.tran 1n 10\n.end\n").unwrap();
    let _ = std::fs::remove_file(&output);
    let mut child = Command::new(env!("CARGO_BIN_EXE_ohmic"))
        .args(["run", "-q", "-o", &output, &deck])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let size = || std::fs::metadata(&output).map_or(0, |file| file.len());
    let begun = std::time::Instant::now();
    while size() < 1 << 20 && begun.elapsed().as_secs() < 60 {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let (is_running, seen) = (child.try_wait().unwrap().is_none(), size());
    let sent = Command::new("kill").args(["-INT", &child.id().to_string()]).status().unwrap();
    assert!(sent.success());
    assert_eq!(child.wait().unwrap().code(), Some(130));
    assert!(is_running && seen >= 1 << 20, "{seen} bytes");
    let table =
        ohmic_results::read_raw(&std::fs::read(&output).unwrap()[..]).unwrap().remove(0).table;
    // The number of points in the header has been filled in.
    assert!(table.rows() * table.columns.len() * 8 >= 1 << 20);
}

#[test]
fn a_ring_oscillator_has_the_period_of_ngspice() {
    // Gate, overlap and junction capacitance load the five stages. The current
    // pulse starts the oscillation at a known time.
    let mut deck = String::from(
        "ring\nvdd vdd 0 pwl(0 0 1n 3.3)\nikick n0 0 pulse(0 50u 1.2n 10p 10p 0.1n 1)\n",
    );
    for (stage, next) in [(0, 1), (1, 2), (2, 3), (3, 4), (4, 0)] {
        deck += &format!(
            "mp{stage} n{next} n{stage} vdd vdd p w=5u l=0.5u ad=5p as=5p\n\
             mn{stage} n{next} n{stage} 0 0 n w=2u l=0.5u ad=2p as=2p\nc{stage} n{stage} 0 10f\n"
        );
    }
    deck += ".model n nmos(level=1 vto=0.5 kp=200u lambda=0.05 tox=8n cgso=0.2n cgdo=0.2n cj=1m)\n\
             .model p pmos(level=1 vto=-0.5 kp=80u lambda=0.05 tox=8n cgso=0.2n cgdo=0.2n cj=1m)\n\
             .ic v(n0)=0\n.options reltol=1e-4\n.tran 10p 8n 0 2p\n\
             .meas tran span trig v(n0) val=1.65 rise=6 targ v(n0) val=1.65 rise=16\n.end\n";
    // ngspice 47 with the same tolerances and steps of at most 1 ps.
    close("period", measure(&deck, "span") / 10.0, 338.23e-12, 1e-3);
}

#[test]
fn oscillators_have_the_frequency_and_swing_of_ngspice() {
    // Deck, signal, level and time to count from, and the results of ngspice 47.
    for (deck, signal, level, from, frequency, swing) in [
        ("hartley", "v(s)", 0.0, "45u", 2_855_439.0, 2.8288),
        ("cross_coupled_lc", "v(a)", 1.8, "30n", 2.076_551e9, 3.7123),
        ("wien_bridge", "v(o)", 0.0, "30m", 1577.97, 18.173),
    ] {
        let path = root().join(format!("examples/oscillators/{deck}.cir"));
        let text = std::fs::read_to_string(path).unwrap().replace("\n.end\n", "\n");
        let text = format!(
            "{text}.meas tran span trig {signal} val={level} rise=1 td={from} targ {signal} val={level} rise=11 td={from}\n\
             .meas tran swing pp {signal} from={from}\n.end\n"
        );
        close(deck, 10.0 / measure(&text, "span"), frequency, 1e-4);
        close(deck, measure(&text, "swing"), swing, 1e-3);
    }
}

/// A divider with a script. ngspice 47 decides in the same way what runs.
fn scripted(statements: &str, script: &str) -> String {
    format!("{DIVIDER_ELEMENTS}{statements}\n.control\n{script}\n.endc\n.end\n")
}

const DIVIDER_ELEMENTS: &str = "Scripted\nV1 in 0 1\nR1 in out 1k\nR2 out 0 1k\n";

#[test]
fn a_script_runs_and_the_netlist_follows_when_it_asks_for_results() {
    // Without `.print` or the like only the script runs.
    let ran = with_deck(&["run", "-"], &scripted(".dc v1 0 1 1", "op\nprint out"));
    assert_eq!((ran.code, ran.stdout.as_str()), (0, "out = 5.000000e-01\n"), "{}", ran.stderr);
    assert!(ran.stderr.contains("only the script ran"), "{}", ran.stderr);
    // The analyses of the netlist run on the circuit as the script left it.
    let deck = scripted(".op\n.print op v(out)", "alter r2 = 3k\necho changed");
    let ran = with_deck(&["run", "-"], &deck);
    assert_eq!(ran.stdout, "changed\nOperating point\n  v(out)  750 mV\n", "{}", ran.stderr);
    let ran = with_deck(&["run", "-", "--no-script"], &deck);
    assert_eq!(ran.stdout, "Operating point\n  v(out)  500 mV\n", "{}", ran.stderr);
    // `--analysis` asks for results too.
    let ran = with_deck(&["run", "-", "-a", "op"], &scripted("", "alter r2 = 3k"));
    assert!(ran.stdout.contains("v(out)   750 mV"), "{}", ran.stdout);
}

#[test]
fn steps_keep_the_changes_of_a_script() {
    let deck = "t\n.param x=1\nV1 a 0 {x}\nR1 a b 1k\nR2 b 0 1k\nD1 0 b dm\n.model dm d is=1e-20\n\
                R3 b 0 1k tc1=0.01\n.step param x 1 2 1\nSTATEMENT\n.control\nalter r1 = 2k\n\
                altermod dm is = 1e-30\noption temp = 127\nop\n.endc\n.end\n";
    let ran = with_deck(&["run", "-", "-f", "csv"], &deck.replace("STATEMENT", ".op"));
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""), "nothing is wrong with the script");
    // R2 beside R3, which is 2k at 127 degrees, below 2k: a quarter of the supply.
    for (at, supply) in [1.0, 2.0].into_iter().enumerate() {
        let line = ran.stdout.lines().nth(at + 1).unwrap();
        let output: f64 = line.split(',').nth(3 + 1).unwrap().parse().unwrap();
        assert!((output / supply - 0.25).abs() < 1e-6, "{}", ran.stdout);
    }
    // The script itself does not follow `.step`.
    let ran = with_deck(&["run", "-"], &deck.replace("STATEMENT", ""));
    assert!(ran.stderr.contains("the sweep of the netlist has no effect here"), "{}", ran.stderr);
}

#[test]
fn scripts_set_the_exit_code() {
    let code = |statements, script| with_deck(&["run", "-"], &scripted(statements, script)).code;
    assert_eq!(code("", "op"), 0);
    assert_eq!(code(".op", "quit 5"), 5);
    // No simulation at all is a failure, as in ngspice.
    assert_eq!(code("", "echo hi"), 1);
    // ngspice gives 0 here, which hides mistakes.
    assert_eq!(code("", "op\nnosuch"), 1);
}

#[test]
fn quit_skips_the_analyses_of_the_netlist() {
    let ran = with_deck(&["run", "-"], &scripted(".op", "echo done\nquit"));
    assert_eq!((ran.code, ran.stdout.as_str()), (0, "done\n"));
}

#[test]
fn text_of_a_script_does_not_mix_with_data() {
    let deck = scripted(".op", "echo hello");
    for format in [&["--json"][..], &["-f", "csv"]] {
        let ran = with_deck(&[&["run", "-"], format].concat(), &deck);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        assert!(!ran.stdout.contains("hello"), "{}", ran.stdout);
        assert!(ran.stderr.contains("hello"), "{}", ran.stderr);
    }
}

#[test]
fn a_script_cannot_replace_its_netlist_or_start_programs() {
    let deck = scratch("scripted.cir");
    let text = scripted("", &format!("op\nwrite {deck}\necho x > {deck}\nshell echo started"));
    std::fs::write(&deck, &text).unwrap();
    let ran = ohmic(&["run", &deck]);
    assert_eq!((ran.code, ran.stdout.as_str()), (1, ""), "{}", ran.stderr);
    assert_eq!(ran.stderr.matches("would destroy the netlist").count(), 2, "{}", ran.stderr);
    assert!(ran.stderr.contains("--allow-shell"), "{}", ran.stderr);
    assert_eq!(std::fs::read_to_string(&deck).unwrap(), text);
    let ran = ohmic(&["run", &deck, "--allow-shell"]);
    assert!(ran.stdout.contains("started"), "{}", ran.stdout);
}

#[test]
fn a_script_writes_outside_the_folder_of_its_netlist_only_with_permission() {
    let folder = PathBuf::from(scratch("write_access"));
    std::fs::create_dir_all(folder.join("own")).unwrap();
    let _ = std::fs::remove_file(folder.join("out.txt"));
    let deck = folder.join("own/deck.cir").display().to_string();
    let own = folder.join("own");
    let commands = format!("op\ncd {}\necho x > inside.txt\necho x > ../out.txt", own.display());
    std::fs::write(&deck, scripted("", &commands)).unwrap();
    let ran = ohmic(&["run", &deck]);
    assert_eq!(ran.code, 1, "{}", ran.stderr);
    assert!(ran.stderr.contains("cannot write `../out.txt`"), "{}", ran.stderr);
    assert!(ran.stderr.contains("--allow-write"), "{}", ran.stderr);
    assert!(own.join("inside.txt").exists() && !folder.join("out.txt").exists());
    let ran = ohmic(&["run", &deck, "--allow-write"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(folder.join("out.txt").exists());
    let ran = ohmic(&["run", &deck, "--allow-write", "--no-script"]);
    assert_eq!(ran.code, 2, "{}", ran.stderr);
}

#[test]
fn check_lists_what_is_in_an_ibis_file() {
    let good = ohmic(&["check", "crates/ohmic-ibis/tests/chip.ibs"]);
    assert_eq!(good.code, 0, "{}", good.stderr);
    for row in [
        "Component Chip 1 by Test House",
        "  2         Y    OUT  100 mOhm  3 nH  2 pF",
        "  OUT       3-state   3.3 V    5 pF    PN--  1 waveform  1 waveform",
    ] {
        assert!(good.stdout.contains(row), "{row}\n{}", good.stdout);
    }
    assert!(good.stderr.contains("`[Add Submodel]` is not used"), "{}", good.stderr);
    let text = std::fs::read_to_string(root().join("crates/ohmic-ibis/tests/chip.ibs")).unwrap();
    let path = scratch("damaged.IBS");
    std::fs::write(&path, text.replace("Model_type       Input", "Model_type       Inptu"))
        .unwrap();
    let bad = ohmic(&["check", &path]);
    assert_eq!(bad.code, 2);
    assert!(bad.stderr.contains("damaged.IBS:28:18"), "{}", bad.stderr);
    assert!(bad.stderr.contains("called `Inptu`"), "{}", bad.stderr);
}

#[test]
fn check_lists_the_pairs_of_an_ibis_file() {
    let good = ohmic(&["check", "crates/ohmic-ibis/tests/pairs.ibs"]);
    assert_eq!(good.code, 0, "{}", good.stderr);
    let words: Vec<String> = good
        .stdout
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    for row in [
        "Pairs of Pairs",
        "1 2 Output - -50 ps 0 s -100 ps",
        "3 4 Input 150 mV - - -",
        // `Vdiff_ac` replaces `vdiff`.
        "6 5 I/O 300 mV 0 s 0 s 0 s",
        "3 4 R100 100 Ohm",
        "7 8 PARTS not only a resistor",
    ] {
        assert!(words.iter().any(|line| line == row), "{row}\n{}", good.stdout);
    }
}

#[test]
fn check_finds_mistakes_in_the_blocks_of_a_script() {
    let ran = with_deck(&["check", "-"], &scripted("", "if 1\nop"));
    assert_eq!(ran.code, 2);
    assert!(ran.stderr.contains("this `if` has no `end`"), "{}", ran.stderr);
    let ran = with_deck(&["check", "-", "--strict"], &scripted("", "op"));
    assert_eq!(ran.code, 0, "{}", ran.stderr);
}

#[test]
fn the_script_example_prints_what_it_states() {
    let ran = ohmic(&["run", "examples/script_load_sweep.cir", "--strict"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    // ngspice 47 prints the same lines.
    let expected = "bandwidth           =  1.59162e+05\n\
                    load 1k gives 5 V and 159.162 kHz\n\
                    bandwidth           =  1.06113e+05\n\
                    load 3k gives 7.5 V and 106.113 kHz\n\
                    bandwidth           =  8.84314e+04\n\
                    load 9k gives 9 V and 88.4314 kHz\n\
                    the best is 9 V\n";
    assert_eq!(ran.stdout, expected);
}

/// `x` and `y` have no path to ground.
const FLOATING: &str = "island\n.param r=1k\nV1 a 0 1\nR1 a 0 {r}\nI1 x y 1m\nR2 x y 1k\n";

#[test]
fn a_floating_part_gives_a_result_and_one_warning() {
    let steps = ".step param r list 1k 2k 3k\n.op\n.dc v1 0 1 0.1\n.end\n";
    let deck = format!("{FLOATING}{steps}");
    let count = |text: &str| text.matches("nothing connects `x` to ground").count();
    let ran = with_deck(&["run", "-"], &deck);
    assert_eq!((ran.code, count(&ran.stderr)), (0, 1), "{}", ran.stderr);
    let place = "warning: point 1 (r=1e3): op: nothing connects";
    assert!(ran.stderr.contains(place), "{}", ran.stderr);
    assert!(ran.stdout.contains("v(x)"), "{}", ran.stdout);

    let ran = with_deck(&["run", "-", "--json", "--quiet"], &deck);
    assert_eq!((ran.code, count(&ran.stderr), count(&ran.stdout)), (0, 0, 1), "{}", ran.stdout);
    assert!(ran.stdout.contains("\"warnings\":[{\"message\":\"nothing"), "{}", ran.stdout);
    assert!(ran.stdout.contains("\"point\":1,\"analysis\":\"op\"}]"), "{}", ran.stdout);
    assert_eq!(with_deck(&["run", "-", "--strict"], &deck).code, 1);
    let ran = with_deck(&["run", "-", "--json"], DIVIDER);
    assert!(ran.stdout.contains("\"warnings\":[]") && ran.stderr.is_empty(), "{}", ran.stderr);
}

#[test]
fn a_script_warns_of_a_floating_part_once() {
    let script = ".control\nforeach v 1 2 3\nalter v1 = $v\nop\nend\nprint @r2[i]\n.endc\n";
    let deck = format!("{FLOATING}{script}.op\n.print op v(x)\n.end\n");
    let ran = with_deck(&["run", "-"], &deck);
    let count = ran.stderr.matches("nothing connects `x` to ground").count();
    assert_eq!((ran.code, count), (0, 1), "{}", ran.stderr);
    // Also where a command needs an operating point that nobody asked for.
    let deck = format!("{FLOATING}.control\nprint @r2[i]\nac dec 1 1 10\n.endc\n.end\n");
    let ran = with_deck(&["run", "-"], &deck);
    assert_eq!(ran.stderr.matches("nothing connects `x`").count(), 1, "{}", ran.stderr);
}

/// `pwr` of a source tells the dialects apart: it keeps the sign in ngspice.
const POWER: &str =
    "power\nR1 a 0 1\nB1 0 a i={pwr(-2, 2)}\n.op\n.meas op square param=pwr(-3,2)\n";

#[test]
fn the_dialect_is_an_option_of_every_command() {
    for (option, expected) in [("ngspice", -4.0), ("pspice", 4.0), ("LTspice", 4.0)] {
        let ran = with_deck(&["run", "-", "--dialect", option, "-f", "csv"], POWER);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        assert_eq!(ran.stdout.lines().last().unwrap().parse(), Ok(expected));
    }
    // Measurements follow it, too.
    let measured = with_deck(&["run", "-", "-d", "pspice"], POWER).stdout;
    assert!(measured.contains("square  9"), "{measured}");
    let deck = "t\nR1 a 0 {r | 0}\n.param r=2\n.op\n";
    assert_eq!(with_deck(&["check", "-"], deck).code, 2);
    assert_eq!(with_deck(&["check", "-", "-d", "pspice"], deck).code, 0);
    let sweep = ["sweep", "-", "-d", "pspice", "-p", "r=1,2"];
    assert_eq!(with_deck(&sweep, deck).code, 0);
    let wrong = with_deck(&["check", "-", "-d", "spice3"], deck);
    assert_eq!(wrong.code, 2);
    assert!(wrong.stderr.contains("hspice, pspice or ltspice"), "{}", wrong.stderr);
}

#[test]
fn the_start_file_of_ngspice_chooses_the_dialect() {
    let folder = scratch("startup");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(format!("{folder}/.spiceinit"), "* mine\nset ngbehavior=ltpsa\n").unwrap();
    let last = |text: &str, options: &[&str]| {
        let deck = format!("{folder}/power.cir");
        std::fs::write(&deck, text).unwrap();
        let ran = with_deck(&[&["run", &deck, "-f", "csv"], options].concat(), "");
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        (ran.stdout.lines().last().unwrap().parse(), ran.stderr.contains("`.spiceinit`"))
    };
    assert_eq!(last(POWER, &[]), (Ok(4.0), true));
    // The command line and the netlist win.
    assert_eq!(last(POWER, &["-d", "ngspice"]), (Ok(-4.0), false));
    assert_eq!(last(&format!("{POWER}.options dialect=ngspice\n"), &[]).0, Ok(-4.0));
}

#[test]
fn a_start_file_leads_to_the_models_of_a_kit() {
    let folder = scratch("kit");
    for (name, text) in [
        (
            "tech/spice/start",
            "setcs sourcepath = ( $sourcepath models )\nosdi '../osdi/part.osdi'\n\
                              set num_threads=8\nset ngbehavior=hsa\n",
        ),
        ("tech/spice/models/part.lib", ".lib tt\n.model m part\n.endl\n"),
        (
            "tech/verilog-a/part/part.va",
            "`include \"disciplines.vams\"\nmodule part(p, n);\n\
                                         inout p, n;\nelectrical p, n;\n\
                                         analog I(p, n) <+ V(p, n) / 50;\nendmodule\n",
        ),
        (
            "work/drawing.spice",
            "* drawing\n.lib part.lib tt\nN1 a 0 m\nI1 0 a 1\n.control\nop\n\
                                alterparam x=2\nprint v(a)\ndc I1 1 2 1\nprint v(a)[1]\n.endc\n\
                                .param x=1\n.end\n",
        ),
    ] {
        let path = std::path::Path::new(&folder).join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let (deck, start) =
        (format!("{folder}/work/drawing.spice"), format!("{folder}/tech/spice/start"));
    let ran = ohmic(&["run", &deck, "--spiceinit", &start]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    for expected in ["v(a) = 5.000000e+01", "v(a)[1] = 1.000000e+02"] {
        assert!(ran.stdout.contains(expected), "{}", ran.stdout);
    }
    assert!(ran.stderr.contains("the dialect `ngspice-hs`"), "{}", ran.stderr);
    assert!(ran.stderr.contains("change nothing here: `set num_threads`"), "{}", ran.stderr);
    let without = ohmic(&["run", &deck]);
    assert!(without.code != 0 && without.stderr.contains("`--spiceinit`"), "{}", without.stderr);
    let missing = ohmic(&["run", &deck, "--spiceinit", "nowhere"]);
    assert!(missing.code != 0 && missing.stderr.contains("cannot read `nowhere`"));
}

/// The same kit, named in each of the ways of ngspice, in each command.
#[test]
fn compiled_models_of_a_kit_are_read_from_their_sources() {
    let folder = scratch("osdi");
    let write = |name: &str, text: &str| {
        let path = std::path::Path::new(&folder).join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path.display().to_string()
    };
    let source = write(
        "kit/verilog-a/part/part.va",
        "`include \"disciplines.vams\"\nmodule part(p, n);\ninout p, n;\nelectrical p, n;\n\
         analog I(p, n) <+ V(p, n) / 50;\nendmodule\n",
    );
    let circuit = "t\n.param v=1\nV1 a 0 {v}\n.model m part\nN1 a 0 m\n.op\n.print op i(v1)\n";
    let name = "../kit/osdi/part.osdi";
    let in_script = write(
        "work/script.cir",
        &format!("{circuit}.control\npre_osdi {name}\nop\nprint i(v1)\n.endc\n"),
    );
    let in_netlist = write("work/netlist.cir", &format!("{circuit}.osdi {name}\n"));
    let beside = write("start/plain.cir", circuit);
    write("start/.spiceinit", &format!("osdi {name}\n"));
    let specification = write(
        "work/a.spec",
        ".netlist script.cir\n.meas op current find i(v1)\n.limit current min=-21m max=-19m\n",
    );
    for deck in [&in_script, &in_netlist, &beside] {
        for command in ["run", "check", "sweep"] {
            let values: &[&str] = if command == "sweep" { &["-p", "v=1,2"] } else { &[] };
            let ran = ohmic(&[&[command, &deck[..]], values].concat());
            assert_eq!(ran.code, 0, "{command} {deck}: {}", ran.stderr);
            let notes = ran.stderr.lines().filter(|line| line.starts_with("note: the Verilog-A"));
            assert_eq!(notes.count(), 1, "{command} {deck}: {}", ran.stderr);
            assert!(ran.stderr.contains("part.va`"), "{}", ran.stderr);
            let has_result = ran.stdout.contains("-20") || ran.stdout.contains("-2.0");
            assert!(command == "check" || has_result, "{command} {deck}: {}", ran.stdout);
        }
        // It is no warning.
        let strict = ohmic(&["check", deck, "--strict"]);
        assert!(strict.code == 0 || deck == &in_script, "{}", strict.stderr);
    }
    let ran = ohmic(&["verify", &specification]);
    assert!(ran.code == 0 && ran.stderr.contains("part.va`"), "{}", ran.stderr);
    std::fs::remove_file(&source).unwrap();
    for (deck, place) in [(&in_script, "W0404"), (&in_netlist, "W0404"), (&beside, "`.spiceinit`")]
    {
        let ran = ohmic(&["run", deck]);
        let has_places = ran.stderr.contains("searched `") && ran.stderr.contains("`verilog-a`");
        assert!(ran.code != 0 && has_places && ran.stderr.contains(place), "{}", ran.stderr);
    }
}

#[test]
fn scripts_keep_the_dialect_and_set_that_of_other_netlists() {
    let other = scratch("power.cir");
    std::fs::write(&other, POWER).unwrap();
    let script = format!(
        ".control\nop\necho first $&v(a)\nset ngbehavior=lta\nsource {other}\nop\n\
         echo second $&v(a)\nset ngbehavior=all\nsource {other}\nop\necho third $&v(a)\n.endc\n"
    );
    let ran = with_deck(&["run", "-", "-d", "pspice"], &format!("{POWER}{script}"));
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    let said: Vec<&str> = ran.stdout.lines().filter(|line| line.contains(' ')).collect();
    for expected in ["first 4", "second 4", "third -4"] {
        assert!(said.contains(&expected), "{}", ran.stdout);
    }
}

/// A netlist with a script and a measurement of its own.
const MEASURED: &str = "Measured
v1 a 0 dc 1 ac 1
r1 a b 1k
r2 b 0 1k
.options acct seed=5 seedinfo
.tran 1u 10u
.meas tran half find v(b) at=5u
.control
set measoutfile=NAME
op
.endc
.end
";

#[test]
fn results_of_meas_also_go_to_the_file_of_a_script() {
    let (deck, name) = (scratch("measured.cir"), scratch("measured.txt"));
    std::fs::write(&deck, MEASURED.replace("NAME", &name)).unwrap();
    let ran = ohmic(&["run", &deck]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    let text = std::fs::read_to_string(&name).unwrap();
    let value = text.trim().strip_prefix("half").unwrap().trim_start().strip_prefix('=').unwrap();
    assert!((value.trim().parse::<f64>().unwrap() - 0.5).abs() < 1e-9, "{text}");
    assert!(ran.stderr.contains("the seed 5"), "{}", ran.stderr);
    assert!(ran.stderr.contains("equations"), "{}", ran.stderr);
}

#[test]
fn a_file_for_measurements_needs_analyses_and_permission() {
    let deck = scratch("unmeasured.cir");
    std::fs::write(&deck, MEASURED.replace("NAME", "/no-such-folder/a.txt")).unwrap();
    let ran = ohmic(&["run", &deck]);
    assert_ne!(ran.code, 0);
    assert!(ran.stderr.contains("cannot write"), "{}", ran.stderr);
    let alone = MEASURED.replace(".meas", "*").replace("NAME", &scratch("never.txt"));
    std::fs::write(&deck, alone).unwrap();
    let ran = ohmic(&["run", &deck]);
    assert!(ran.stderr.contains("`measoutfile` has no effect"), "{}", ran.stderr);
    assert!(ran.stderr.contains("`acct` and `seedinfo` have no effect"), "{}", ran.stderr);
}

#[test]
fn a_device_beyond_its_ratings_gives_an_exit_code() {
    let deck = |derate: &str| {
        format!(
            "ratings\nv1 a 0 10\nr1 a b 50 bv_max=12\nr2 b 0 50\n.op\n.losses\n.ratings derate={derate}\n.end\n"
        )
    };
    let passed = with_deck(&["run", "-"], &deck("0.5"));
    assert_eq!(passed.code, 0, "{}", passed.stderr);
    assert!(passed.stdout.contains("not checked, without ratings: r2"), "{}", passed.stdout);
    assert!(passed.stdout.contains("balance: 1 W given, 1 W lost"), "{}", passed.stdout);
    let failed = with_deck(&["run", "-"], &deck("0.4"));
    assert_eq!(failed.code, 3, "{}", failed.stdout);
    assert!(failed.stdout.contains("FAIL"), "{}", failed.stdout);
}

/// Results that go to a file during the run give the same report and exit code.
#[test]
fn ratings_count_when_rows_go_to_a_file() {
    let file = scratch("ratings.csv");
    let deck =
        "ratings\nv1 a 0 10\nr1 a b 50 bv_max=12\nr2 b 0 50\n.tran 1u 10u\n.save v(b)\n.losses
.ratings derate=0.4\n.end\n";
    let shown = with_deck(&["run", "-"], deck);
    let written = with_deck(&["run", "-", "-o", &file], deck);
    assert_eq!((shown.code, written.code), (3, 3), "{}", written.stderr);
    assert_eq!(shown.stdout, written.stdout);
    assert!(std::fs::read_to_string(file).unwrap().starts_with("time,v(b)\n"));
}

/// In a script the tables are plots, and the script chooses the exit code.
#[test]
fn a_script_can_ask_whether_a_device_fails() {
    let deck = |limit: &str| {
        format!(
            "ratings\nv1 a 0 10\nr1 a 0 50 bv_max={limit}\n.losses\n.ratings\n.control\nop\nprint losses1.loss(r1)
if ratings1.failed > 0\n  quit 3\nend\n.endc\n.end\n"
        )
    };
    let failed = with_deck(&["run", "-"], &deck("5"));
    assert_eq!(failed.code, 3, "{}", failed.stderr);
    assert!(failed.stdout.contains("2.000000e+00"), "{}", failed.stdout);
    assert_eq!(with_deck(&["run", "-"], &deck("50")).code, 0);
}
