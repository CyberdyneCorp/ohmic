//! Runs scripts on real circuits and compares what they print with ngspice.
//! The expected numbers are the output of ngspice 47 for the same netlists.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_base::CancelToken;
use ohmic_control::{
    Console, Ending, Interpreter, NetlistSimulator, Permissions, Report, Script, Simulator,
    script_lines,
};
use ohmic_session::Session;

/// What a script printed and reported.
#[derive(Default)]
struct Shown {
    out: String,
    errors: Vec<String>,
}

impl Console for Shown {
    fn output(&mut self, text: &str) {
        self.out.push_str(text);
    }

    fn error(&mut self, message: &str) {
        self.errors.push(message.to_owned());
    }

    fn warning(&mut self, _: &str) {}
}

const DIODE: &str = "Script reference
.param rl=2k
V1 in 0 dc 1 ac 1 sin(0.5 1 100k)
R1 in out 1k
R2 out 0 {rl}
C1 out 0 1n
D1 out d dm
R3 d 0 500
.model dm d is=1e-14 n=1.2 cjo=5p
";

const PULSE: &str = "Pulse
V1 in 0 dc 1 ac 1 pulse(0 5 0 1n 1n 5u 10u)
R1 in out 1k
C1 out 0 1n
";

fn run(circuit: &str, script: &str) -> (Report, Shown) {
    let text = format!("{circuit}.control\n{script}\n.endc\n.end\n");
    let (_, loaded) = Session::parse("test.cir".into(), text, &[]);
    let cancel = CancelToken::default();
    let mut simulator = NetlistSimulator::new(&loaded, &[], &cancel);
    let mut shown = Shown::default();
    let script = Script::parse(&script_lines(&loaded));
    let report =
        Interpreter::new(&mut simulator, &mut shown, &cancel, Permissions::default()).run(&script);
    (report, shown)
}

/// Runs a script without errors and compares its `echo` lines, one number each.
#[track_caller]
fn compare(circuit: &str, script: &str, expected: &[(f64, f64)]) {
    let (_, shown) = run(circuit, &format!("set csnumprec=12\n{script}"));
    assert_eq!(shown.errors, [""; 0]);
    let echoed: Vec<f64> =
        shown.out.lines().filter_map(|line| line.strip_prefix("= ")?.parse().ok()).collect();
    assert_eq!(echoed.len(), expected.len(), "{}", shown.out);
    for (at, (value, (reference, relative))) in echoed.iter().zip(expected).enumerate() {
        let off = (value - reference).abs() / reference.abs();
        assert!(off <= *relative, "value {at}: {value}, ngspice {reference}, off by {off:.1e}");
    }
}

#[test]
fn altered_circuits_have_the_operating_points_of_ngspice() {
    let script = "op\necho = $&v(out)\nalter r1 = 3k\nop\necho = $&v(out)\nalter v1 dc = 2\nop\n\
                  echo = $&v(out)\naltermod dm is = 1e-12\nop\necho = $&v(out)\n\
                  alterparam rl = 1k\nreset\nop\necho = $&v(out)";
    let expected = [
        (6.579718139439e-1, 1e-6),
        (3.999952566297e-1, 1e-6),
        (7.284429887350e-1, 1e-6),
        (6.445463486802e-1, 1e-6),
        (4.999505933141e-1, 1e-6),
    ];
    compare(DIODE, script, &expected);
}

#[test]
fn sweeps_and_their_functions_agree_with_ngspice() {
    let script = "alterparam rl = 1k\nreset\ndc v1 0 2 0.5\necho = $&vecmax(v(out))\necho = $&mean(v(out))\n\
                  echo = $&stddev(v(out))\nac dec 5 1k 10meg\necho = $&vdb(out)[10]\n\
                  echo = $&vp(out)[10]\nmeas ac f3 when vdb(out)=-9\necho = $&f3\n\
                  noise v(out) v1 dec 40 10 100k\necho = $&onoise_total";
    let expected = [
        (8.719560185653e-1, 1e-4),
        (4.689528670524e-1, 1e-4),
        (3.520288428463e-1, 1e-4),
        (-6.44746943478, 1e-6),
        (-3.05951971036e-1, 1e-6),
        (3.13313e5, 1e-5),
        (8.949237904121e-7, 1e-6),
    ];
    compare(DIODE, script, &expected);
}

#[test]
fn transients_and_their_spectra_agree_with_ngspice() {
    let script = "alterparam rl = 1k\nreset\ntran 50n 40u 0 50n\nmeas tran vmax max v(out)\necho = $&vmax\n\
                  meas tran tr trig v(out) val=0.2 rise=1 targ v(out) val=0.2 rise=2\n\
                  echo = $&tr\nlet e = integ(v(out))\necho = $&e[length(e)-1]\n\
                  linearize\necho = $&length(v(out))\necho = $&v(out)[100]\n\
                  set specwindow=blackman\nfft v(out)\necho = $&mag(v(out))[4]\n\
                  echo = $&mag(v(out))[8]\nsetplot previous\nset specwindow=triangle\n\
                  fft v(out)\necho = $&mag(v(out))[4]";
    let expected = [
        (7.11742e-1, 1e-5),
        (1e-5, 1e-5),
        (9.956383138960e-6, 1e-5),
        (801.0, 0.0),
        (3.922049216828e-1, 1e-5),
        (3.176586655303e-1, 1e-5),
        (2.041369524195e-2, 1e-5),
        (2.313658463593e-1, 1e-5),
    ];
    compare(DIODE, script, &expected);
}

#[test]
fn fourier_prints_the_table_of_ngspice() {
    let (_, shown) = run(PULSE, "tran 0.5u 20u\nfourier 100k v(out)");
    assert_eq!(shown.errors, [""; 0]);
    let head = "Fourier analysis for v(out):\n  No. Harmonics: 10, THD: 20.1198 %, Gridsize: 200, \
                Interpolation Degree: 1, No. Periods: 1\n\n\
                Harmonic Frequency   Magnitude   Phase       Norm. Mag   Norm. Phase\n\
                -------- ---------   ---------   -----       ---------   -----------\n";
    assert!(shown.out.starts_with(head), "{}", shown.out);
}

#[test]
fn print_lays_out_an_ac_analysis_as_ngspice_does() {
    let (_, shown) = run(PULSE, "ac dec 1 1 1k\nprint v(out) vm(out)\nprint line vm(out)[1,2]");
    assert_eq!(shown.errors, [""; 0]);
    let rule = "-".repeat(80);
    // Without the date.
    let start = "                                     Pulse\n                                     \
                 AC Analysis  ";
    let table = format!(
        "\n{rule}\nIndex   frequency       v(out)                          \n{rule}\n\
         0\t1.000000e+00\t1.000000e+00,\t-6.28319e-06\t\n\
         1\t1.000000e+01\t1.000000e+00,\t-6.28319e-05\t\n\
         2\t1.000000e+02\t9.999996e-01,\t-6.28318e-04\t\n\
         3\t1.000000e+03\t9.999605e-01,\t-6.28294e-03\t\n"
    );
    assert!(shown.out.starts_with(start), "{}", shown.out);
    assert!(shown.out.contains(&table), "{}", shown.out);
    let line = "vm(out)[1,2] = (  1.000000e+00\t9.999998e-01\t)\n";
    assert!(shown.out.ends_with(line), "{}", shown.out);
}

#[test]
fn run_performs_the_analyses_of_the_netlist() {
    let circuit = format!("{PULSE}.dc v1 0 1 1\n.ac dec 1 1 10\n.csparam half = {{1/2}}\n");
    let (report, shown) = run(&circuit, "run\necho $plots $curplot $&half\nquit 4");
    assert_eq!(shown.errors, [""; 0]);
    assert_eq!(shown.out, "const ac1 dc1 dc1 0.5\n");
    assert!(report.simulated);
    assert_eq!(report.ending, Ending::Quit(4));
}

#[test]
fn a_change_to_nothing_is_an_error() {
    let (_, shown) =
        run(PULSE, "alter r9 = 5\nalter r1 nosuch = 5\naltermod m is = 1\nalterparam p = 3");
    assert_eq!(shown.errors.len(), 4, "{:?}", shown.errors);
    for (error, name) in shown.errors.iter().zip(["r9", "nosuch", "`m`", "`p`"]) {
        assert!(error.starts_with("test.cir:") && error.contains(name), "{error}");
    }
}

#[test]
fn a_coupling_follows_an_altered_inductor() {
    let circuit = "Coupled\nV1 a 0 dc 1 ac 1\nR1 a b 1k\nL1 b 0 1m\nL2 c 0 4m\nK1 L1 L2 0.5\n\
                   R2 c 0 1k\n";
    let script = "ac lin 1 100k 100k\necho = $&vm(c)\nalter l1 = 9m\nac lin 1 100k 100k\n\
                  echo = $&vm(c)\necho = $&@l1[inductance]\nreset\nac lin 1 100k 100k\n\
                  echo = $&vm(c)";
    let expected = [(1.996565e-1, 1e-6), (1.490104e-1, 1e-6), (9e-3, 0.0), (1.996565e-1, 1e-6)];
    compare(circuit, script, &expected);
    let (_, shown) = run(circuit, "alter l9 = 1m\nalter l1 = 0/1-1m\nac lin 1 1k 1k");
    assert_eq!(shown.errors.len(), 2, "{:?}", shown.errors);
    assert!(shown.errors[0].contains("there is no inductor `l9`"), "{:?}", shown.errors);
}

#[test]
fn reset_takes_back_options() {
    let circuit = "Warm\nV1 a 0 1\nR1 a 0 1k tc1=0.01\n";
    let script = "option temp = 100\nop\necho = $&i(v1)\nreset\nop\necho = $&i(v1)";
    compare(circuit, script, &[(-5.78035e-4, 1e-6), (-1e-3, 1e-6)]);
}

#[test]
fn complex_vectors_count_with_their_real_part_in_text() {
    let circuit = "Filter\nV1 a 0 dc 1 ac 1\nR1 a b 1k\nC1 b 0 1u\n";
    let script = "ac lin 1 159 159\necho = $&v(b)\nif $&v(b) > 0.4\necho = 1\nend\n\
                  alter r1 = $&v(b)\necho = $&@r1[resistance]";
    let real = 1.0 / (1.0 + (std::f64::consts::TAU * 0.159_f64).powi(2));
    compare(circuit, script, &[(real, 1e-6), (1.0, 0.0), (real, 1e-6)]);
}

#[test]
fn the_inverse_transform_restores_a_transient() {
    // 41 points are padded to 64 for the transform.
    let script = "tran 1u 40u\nlinearize v(out)\nlet back = ifft(fft(v(out)))\n\
                  echo = $&length(back)\necho = $&vecmax(abs(back-v(out)))+1";
    let (_, shown) = run(PULSE, script);
    assert_eq!(shown.errors, [""; 0]);
    assert!(shown.out.starts_with("= 41\n"), "{}", shown.out);
    let off = shown.out.lines().nth(1).unwrap();
    let off: f64 = off.trim_start_matches("= ").trim_end_matches("+1").parse().unwrap();
    assert!(off < 1e-9, "{off}");
}

#[test]
fn small_signal_analyses_agree_with_ngspice() {
    // The pole is 1/(R C) of the divider.
    const FILTER: &str = "t\nV1 in 0 dc 1 ac 1\nR1 in out 1k\nC1 out 0 1n\nR2 out 0 3k\n";
    let script = "tf v(out) v1\necho = $&transfer_function\nprint output_impedance_at_v(out) > /dev/null\n\
                  pz in 0 out 0 vol pol\nlet p = pole(1)\necho = $&p\nsens v(out)\necho = $&r2\n\
                  noise v(out) v1 dec 10 1 1g\necho = $&onoise_total";
    let expected = [(0.75, 1e-9), (-4e6 / 3.0, 1e-9), (6.25e-5, 1e-6), (2.033_301_70e-6, 1e-3)];
    compare(FILTER, script, &expected);
}

#[test]
fn altered_parameters_are_still_stepped() {
    let text = format!("{DIODE}.step param rl list 1k 3k\n.op\n.end\n");
    let points = |given: &[(String, f64)]| {
        let cancel = CancelToken::default();
        let (_, loaded) = Session::parse("t.cir".into(), text.clone(), given);
        let mut simulator = NetlistSimulator::new(&loaded, given, &cancel);
        simulator.alter_parameter("rl", 5e3).unwrap();
        simulator.reset().unwrap();
        let session = simulator.session().unwrap();
        (session.deck().parameters["rl"], session.step_points().unwrap().len())
    };
    // `alterparam` stands for the value in the netlist, which `.step` replaces.
    assert_eq!(points(&[]), (5e3, 2));
    // A value fixed from outside is not stepped, and the script may change it.
    assert_eq!(points(&[("rl".to_owned(), 1e3)]), (5e3, 1));
}
