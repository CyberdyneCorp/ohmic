//! Runs scripts on real circuits and compares what they print with ngspice.
//! The expected numbers are the output of ngspice 47 for the same netlists.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use ohmic_base::CancelToken;
use ohmic_control::{
    Console, Ending, Interpreter, Line, NetlistSimulator, Permissions, Place, Report, Script,
    Simulator, WriteAccess, script_lines,
};
use ohmic_session::{LoadContext, Loaded, NetlistFiles, Session};

/// What a script printed and reported.
#[derive(Default)]
struct Shown {
    out: String,
    errors: Vec<String>,
    warnings: Vec<String>,
}

impl Console for Shown {
    fn output(&mut self, text: &str) {
        self.out.push_str(text);
    }

    fn error(&mut self, message: &str) {
        self.errors.push(message.to_owned());
    }

    fn warning(&mut self, message: &str) {
        self.warnings.push(message.to_owned());
    }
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

/// Lets scripts write their files into the folders of the tests.
fn anywhere() -> Permissions {
    Permissions { writes: WriteAccess::anywhere(), ..Permissions::default() }
}

fn run(circuit: &str, script: &str) -> (Report, Shown) {
    let text = format!("{circuit}.control\n{script}\n.endc\n.end\n");
    let (_, loaded) = Session::parse("test.cir".into(), text, &[]);
    run_loaded(&loaded)
}

fn run_loaded(loaded: &Loaded) -> (Report, Shown) {
    let cancel = CancelToken::default();
    let mut simulator = NetlistSimulator::new(loaded, &[], &cancel);
    let mut shown = Shown::default();
    let script = Script::parse(&script_lines(loaded));
    let report = Interpreter::new(&mut simulator, &mut shown, &cancel, anywhere()).run(&script);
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

/// Files that somebody changes after each time that one is read.
#[derive(Debug, Default)]
struct Changing(AtomicUsize);

impl NetlistFiles for Changing {
    fn locate(&self, path: &Path) -> std::io::Result<PathBuf> {
        Ok(path.to_owned())
    }

    fn read(&self, _identity: &Path) -> std::io::Result<Vec<u8>> {
        let count = self.0.fetch_add(1, Ordering::Relaxed);
        Ok(format!(".param r={}k\n", 2 * count + 1).into_bytes())
    }
}

/// ngspice 47 gives 0.5 V twice, too: the circuit stays the one that was read. Only `source` reads
/// the files again.
#[test]
fn a_reset_reads_no_file_again() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("control_reset");
    std::fs::create_dir_all(&folder).unwrap();
    let circuit = "include\n.include vals.inc\nV1 a 0 1\nR1 a b 1k\nR2 b 0 {r}\n";
    std::fs::write(folder.join("circuit.cir"), format!("{circuit}.end\n")).unwrap();
    let shown = folder.display();
    let script = format!(
        "op\necho $&v(b)\nrepeat 3\nreset\nop\n\
         tran 1u 2u\nend\nop\necho $&v(b)\nsource {shown}/circuit.cir\nop\necho $&v(b)"
    );
    let text = format!("{circuit}.control\n{script}\n.endc\n.end\n");
    let files = Arc::new(Changing::default());
    let counted: Arc<dyn NetlistFiles> = files.clone();
    let context = LoadContext { files: counted, ..LoadContext::default() };
    let (_, loaded) = Session::parse_in(folder.join("main.cir"), text, &[], context);
    let (_, shown) = run_loaded(&loaded);
    assert_eq!((&shown.errors[..], &shown.warnings[..]), (&[][..], &[][..]));
    let values: Vec<&str> = shown.out.lines().filter(|line| line.starts_with('0')).collect();
    assert_eq!(values, ["0.5", "0.5", "0.75"]);
    // At the start, and for `source`.
    assert_eq!(files.0.load(Ordering::Relaxed), 2);
}

/// Also if a file is gone, and for models in Verilog-A however often they change. Data are read again.
#[test]
fn a_reset_keeps_files_that_are_removed_or_changed() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("control_kept");
    std::fs::create_dir_all(&folder).unwrap();
    let write = |name: &str, text: &str| std::fs::write(folder.join(name), text).unwrap();
    let model = |ohms: u32| {
        format!(
            "`include \"disciplines.vams\"\nmodule part(p, n); inout p, n; electrical p, n;\n\
             analog I(p, n) <+ V(p, n) / {ohms}; endmodule\n"
        )
    };
    write("vals.inc", ".param r=2\n");
    write("part.va", &model(1));
    write("bits", "0 1s\n");
    let circuit = "kept\n.include vals.inc\n.hdl part.va\n.model m part\nV1 a 0 1\n\
                   R1 a 0 {r}\nN1 a 0 m\nA1 [d] s\n.model s d_source(input_file=bits)\n";
    let path = folder.join("main.cir");
    let (_, loaded) = Session::parse_in(path, circuit.to_owned(), &[], LoadContext::default());
    let cancel = CancelToken::default();
    let mut simulator = NetlistSimulator::new(&loaded, &[], &cancel);
    let mut shown = Shown::default();
    let mut interpreter = Interpreter::new(&mut simulator, &mut shown, &cancel, anywhere());
    std::fs::remove_file(folder.join("vals.inc")).unwrap();
    for ohms in 2..6 {
        write("part.va", &model(ohms));
        write("bits", if ohms < 5 { "0 1s\n" } else { "0 0s\n" });
        let round = "reset\ntran 1u 2u\necho = $&i(v1)[1] $&d[1]".lines().enumerate();
        let line = |(at, text): (usize, &str)| Line {
            place: Place { file: "test".into(), line: at },
            text: text.to_owned(),
        };
        interpreter.run(&Script::parse(&round.map(line).collect::<Vec<_>>()));
    }
    assert_eq!(shown.errors, [""; 0]);
    let values: Vec<&str> = shown.out.lines().filter(|line| line.starts_with('=')).collect();
    assert_eq!(values, ["= -1.5 1", "= -1.5 1", "= -1.5 1", "= -1.5 0"]);
}

/// A netlist may ask for a transient analysis in its script only.
#[test]
fn what_the_analysis_of_a_script_leaves_out_is_reported_once() {
    let circuit = "strip\nV1 a 0 dc 1 ac 1\nR1 b 0 50\n\
                   A1 %hd(a 0) %hd(b 0) %vd(a 0) %vd(b 0) m\n.model m mlin(l=1m)\n";
    let (_, shown) = run(circuit, "ac lin 1 1g 1g\nop");
    assert_eq!(shown.warnings, [""; 0]);
    let (report, shown) = run(circuit, "tran 1p 10p\nac lin 1 1g 1g\ntran 1p 20p");
    assert_eq!(report.errors, 0);
    assert_eq!(shown.warnings.len(), 1, "{:?}", shown.warnings);
    assert!(shown.warnings[0].contains("over time the strip is a wire"), "{:?}", shown.warnings);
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
fn altered_lines_have_the_response_of_ngspice() {
    let circuit = "lines\nV1 in 0 dc 1 ac 1\nR1 in a 30\nT1 a 0 b 0 z0=50 td=1n\nR2 b 0 70\n\
                   O1 b 0 c 0 lo\nR3 c 0 40\n.model lo ltra r=5 l=250n c=100p len=1\n.end\n";
    let show = "ac lin 1 170meg 170meg\necho = $&vm(c)\n";
    let script = format!(
        "{show}alter t1 z0 = 80\n{show}alter @t1[td] = 2n\n{show}altermod lo r = 20\n{show}"
    );
    let expected = [3.778_566_055_4e-1, 2.954_825_065_4e-1, 2.921_707_822_3e-1, 2.522_430_380_7e-1];
    compare(circuit, &script, &expected.map(|value| (value, 1e-9)));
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
    let (_, shown) = run(circuit, "alter l9 = 1m\nalter k9 = 1\nalter k1 = 1.2");
    assert_eq!(shown.errors.len(), 3, "{:?}", shown.errors);
    assert!(shown.errors[0].contains("there is no inductor `l9`"), "{:?}", shown.errors);
    assert!(shown.errors[1].contains("there is no coupling `k9`"), "{:?}", shown.errors);
    // ngspice 47 has the same, and also only a message beyond 1.
    let script = "alter k1 = 0.9\nac lin 1 100k 100k\necho = $&vm(c)\nalter k1 = 1.05\n\
                  ac lin 1 100k 100k\necho = $&vm(c)";
    compare(circuit, script, &[(3.513839e-1, 1e-6), (3.939235e-1, 1e-6)]);
}

/// Between the changes the couplings are impossible, too, but no analysis runs then.
#[test]
fn altered_couplings_that_are_not_possible_give_a_warning() {
    let circuit = "Three\nV1 a 0 1\nR1 a b 1k\nL1 b 0 1m\nL2 c 0 1m\nL3 d 0 1m\nR2 c 0 1k\nR3 d 0 1k\n\
                   K12 L1 L2 0\nK23 L2 L3 0\nK13 L1 L3 0\n";
    let warnings = |last: &str| {
        let script = format!("alter k12 = 0.96\nalter k23 = 0.99\nalter k13 = {last}\nop\nop");
        run(circuit, &script).1.warnings
    };
    assert_eq!(warnings("0.98"), [""; 0]);
    let found = warnings("0.8");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("are not possible together"), "{found:?}");
    assert_eq!(warnings("1.05").len(), 1);
}

#[test]
fn sizes_on_a_card_and_the_first_of_two_models_count() {
    // `.option scale` also holds for the sizes on the card. Values of ngspice 47.
    let circuit = "Card\n.option scale=1e-6\n\
                   .model n nmos(level=1 l=2 w=20 nrd=100 rsh=10 vto=1 kp=1e-4)\n\
                   .model n nmos(level=1 l=5 w=20 vto=2)\nV1 d 0 3\nV2 g 0 3\nM1 d g 0 0 n\n\
                   M2 d g 0 0 n l=4\n";
    let script = "op\necho = $&@m1[id]\necho = $&@m2[id]";
    compare(circuit, script, &[(1.712251e-3, 1e-6), (9.901233e-4, 1e-6)]);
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

/// `ally` stands for all vectors but the scale, as in `print`.
#[test]
fn the_type_of_all_vectors_can_be_set() {
    let circuit = "Divider\nV1 1 0 1\nR1 1 2 1k\nR2 2 0 1k\n";
    let (_, shown) = run(circuit, "tran 1u 10u\nsettype decibel ally\ndisplay");
    assert_eq!(shown.errors, Vec::<String>::new());
    let kinds: Vec<&str> = shown.out.lines().filter(|line| line.contains("real, ")).collect();
    assert_eq!(kinds.len(), 4, "{kinds:?}");
    for line in kinds {
        assert_eq!(line.contains("decibel"), !line.trim().starts_with("time "), "{line}");
    }
}

#[test]
fn noise_can_be_given_as_a_power() {
    // Values of ngspice 47.
    let circuit = "Divider\nV1 1 0 dc 0 ac 1\nR1 1 2 1k\nR2 2 0 1k\nC2 2 0 1n\n";
    let analysis = "noise v(2) v1 dec 1 1k 100k 1\necho = $&onoise_total\nsetplot previous\n\
                    echo = $&onoise_spectrum[0]\necho = $&onoise_r1[0]\necho = $&frequency[0]";
    let script = format!("set sqrnoise\n{analysis}\nunset sqrnoise\n{analysis}");
    let expected: [f64; 4] = [7.744043e-13, 8.287951e-18, 4.143976e-18, 1e3];
    let roots = [expected[0].sqrt(), expected[1].sqrt(), expected[2].sqrt(), 1e3];
    let expected: Vec<_> = expected.into_iter().chain(roots).map(|value| (value, 1e-6)).collect();
    compare(circuit, &script, &expected);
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

#[test]
fn parameters_of_subcircuits_can_be_altered() {
    let circuit = "Subcircuits\n.subckt subr in out rint1 = 6\n.param rint = 5\n.param rint2 = 8\n\
                   R0 in out {rint}\nR1 in out {rint1}\nR2 in out {rint2}\n.ends\n\
                   Xr 2 0 subr rint = 7 rint1 = 9\nv2 2 0 1\n";
    let script = "op\necho = $&i(v2)\nalterparam subr rint = 13\nalterparam subr rint1 = 15\n\
                  alterparam subr rint2 = 17\nop\necho = $&i(v2)\nreset\nop\necho = $&i(v2)";
    // The change waits for `reset`, and also replaces what the instance gives.
    let before = 1.0 / 7.0 + 1.0 / 9.0 + 1.0 / 8.0;
    let after = 1.0 / 13.0 + 1.0 / 15.0 + 1.0 / 17.0;
    compare(circuit, script, &[(-before, 1e-9), (-before, 1e-9), (-after, 1e-9)]);
    let (_, shown) = run(circuit, "alterparam subr nosuch = 1");
    assert_eq!(shown.errors.len(), 1, "{:?}", shown.errors);
}

#[test]
fn altermod_finds_the_model_of_a_device() {
    let circuit = "Model\nv1 1 0 1\nr1 1 2 1k\nr2 2 0 rm\n.model rm r r=1k\n";
    let script = "altermod r2 r = 3k\nop\necho = $&v(2)";
    compare(circuit, script, &[(0.75, 1e-9)]);
}

/// ngspice has no such parameter then. Saying nothing would look like a result.
#[test]
fn altermod_refuses_what_has_no_effect() {
    let circuit = "Levels\nvd d 0 2\nvg g 0 3\nm1 d g 0 0 mm w=10u l=2u\nz1 d 0 0 mz\n\
                   .model mm nmos level=3 vto=1 tox=20n\n.model mz nmf\n";
    for (change, reason) in [
        ("mm lambda = 0.1", "`lambda` has no effect"),
        ("mm ucrit = 1k", "`ucrit`"),
        ("mm level = 2", "`level`"),
        ("mz fc = 0.3", "`fc`"),
    ] {
        let (_, shown) = run(circuit, &format!("altermod {change}\nop"));
        assert_eq!(shown.errors.len(), 1, "{change}: {:?}", shown.errors);
        assert!(shown.errors[0].contains(reason), "{change}: {:?}", shown.errors);
    }
    let (_, shown) = run(circuit, "altermod mm theta = 0.1\naltermod mz beta = 1m\nop");
    assert!(shown.errors.is_empty(), "{:?}", shown.errors);
    // The reason why `lambda` is left out names `kappa`, which works.
    let both = circuit.replace("vto=1", "vto=1 lambda=0.1");
    let (_, shown) = run(&both, "altermod mm kappa = 0.4\nop");
    assert!(shown.errors.is_empty(), "{:?}", shown.errors);
}

/// It once said that no element uses the model.
#[test]
fn altermod_says_that_the_cards_of_a_numerical_model_are_fixed() {
    let circuit = "Cards\n.param life=1u\nv1 1 0 0.6\nd1 1 0 step\n.model step numd level=1\n\
                   + options defa=1p\n+ x.mesh w=1 n=20\n+ domain num=1 material=1\n\
                   + material num=1 silicon tp={life}\n+ doping unif n.type conc=1e17\n\
                   + doping unif p.type conc=1e18 x.l=0 x.h=0.5\n+ models srh\n";
    let (_, shown) = run(circuit, "altermod step tp = 1n\nop");
    assert_eq!(shown.errors.len(), 1, "{:?}", shown.errors);
    assert!(shown.errors[0].contains("`altermod` cannot change `tp`"), "{:?}", shown.errors);
    let (_, shown) = run(circuit, "alterparam life = 1n\nreset\nop");
    assert!(shown.errors.is_empty(), "{:?}", shown.errors);
}

#[test]
fn a_temperature_sweep_reaches_every_expression() {
    let circuit = "Temper\n.param rt={1k+10*temper}\nv1 1 0 1\nr1 1 2 1k\nr2 2 0 {rt}\n";
    let script = "dc temp 0 100 50\necho = $&v(2)[0]\necho = $&v(2)[1]\necho = $&v(2)[2]\n\
                  save all @v1[dc]\ndc v1 1 2 1 temp 0 100 100\necho = $&v(2)[1]\necho = $&v(2)[2]\n\
                  let given = @v1[dc]\necho = $&given[2]\necho = $&given[3]";
    let at = |ohms: f64| ohms / (1e3 + ohms);
    let expected = [at(1e3), at(1.5e3), at(2e3), 2.0 * at(1e3), at(2e3), 1.0, 2.0];
    compare(circuit, script, &expected.map(|value| (value, 1e-7)));
}

#[test]
fn transients_can_be_cut_out() {
    let script = "tran 0.1u 20u\nlet cut-tstart = 5u\nlet cut-tstop = 10u\nlet all = length(time)\n\
                  cutout\necho $curplotname\nif time[0] > 5u and time[length(time)-1] <= 10u\n\
                  echo inside\nend\necho = $&vecmax(v(in))";
    let (_, shown) = run(PULSE, script);
    assert_eq!(shown.errors, [""; 0]);
    assert!(shown.out.contains("(cut out)\ninside\n= 5"), "{}", shown.out);
}

#[test]
fn every_analysis_draws_new_noise() {
    let circuit = "Noise\nv1 1 0 dc 2 trnoise(1m 10n 0 0)\nr1 1 0 1\n";
    let script = "tran 10n 20u\nlet a = v(1)\nlet da = stddev(a)\necho = $&mean(a)\necho = $&da\n\
                  let const.first = a[50]\ntran 10n 20u\nif v(1)[50] = first\necho same\nend";
    let (_, shown) = run(circuit, script);
    assert_eq!(shown.errors, [""; 0]);
    assert!(!shown.out.contains("same"), "{}", shown.out);
    let values: Vec<f64> =
        shown.out.lines().filter_map(|line| line.strip_prefix("= ")?.parse().ok()).collect();
    assert!((values[0] - 2.0).abs() < 2e-4, "{values:?}");
    // Straight lines between independent values have 2/3 of their variance.
    assert!((0.7e-3..1.0e-3).contains(&values[1]), "{values:?}");
}

/// Both commands make plots, of which that with the harmonics is the current
/// one afterwards.
#[test]
fn periodic_analyses_are_commands() {
    let script = "pss 100k 10u out 64 6\necho $curplotname\nprint mag(v(in))[0]\n\
                  print pss3.stable\nprint vecmax(pss1.v(in))\nhb 100k 5\necho $curplotname\n\
                  print mag(v(in))[0]\nprint length(hb4.time)\nprint hb5.truncation\nhb 1k";
    let (report, shown) = run(PULSE, script);
    assert_eq!((report.errors, shown.errors.len()), (1, 1), "{:?}", shown.errors);
    assert!(shown.errors[0].contains("expected `.hb"), "{:?}", shown.errors);
    let names: Vec<&str> = shown.out.lines().filter(|line| line.ends_with("Analysis")).collect();
    let expected = ["Frequency Domain Periodic Steady State Analysis", "Harmonic Balance Analysis"];
    assert_eq!(names, expected);
    let values: Vec<f64> =
        shown.out.lines().filter_map(|line| line.split_once(" = ")?.1.parse().ok()).collect();
    // The pulse of 5 V is up for half of the period, and for one of its edges.
    let [pss_mean, stable, top, hb_mean, points, truncation] = values[..] else {
        panic!("{}", shown.out)
    };
    assert!((pss_mean - 2.5).abs() < 0.01 && (hb_mean - 2.5).abs() < 0.05, "{}", shown.out);
    assert!(stable == 1.0 && (top - 5.0).abs() < 1e-9 && points > 11.0, "{}", shown.out);
    assert!(truncation > 0.0, "{}", shown.out);
}

/// The netlists of ngspice for `pss` look for the frequency in this way.
#[test]
fn spectra_are_measured_as_sp() {
    let script = "tran 0.1u 100u\nlinearize v(out)\nfft v(out)\nlet size = db(v(out))\n\
                  meas sp peak MAX_AT size from=50k to=1meg\necho = $&peak\n\
                  pss 100k 10u out 64 6\nmeas sp peak MAX_AT vm(out) from=50k to=400k\n\
                  echo = $&peak\nhb 100k 5\nmeas sp peak MAX_AT vm(out) from=50k to=400k\n\
                  echo = $&peak\nmeas tran wrong MAX_AT vm(out)";
    let (_, shown) = run(PULSE, script);
    assert_eq!(shown.errors.len(), 1, "{:?}", shown.errors);
    assert!(shown.errors[0].contains("does not apply"), "{:?}", shown.errors);
    let peaks: Vec<f64> =
        shown.out.lines().filter_map(|line| line.strip_prefix("= ")?.parse().ok()).collect();
    assert_eq!(peaks.len(), 3, "{}", shown.out);
    // The lines of `fft` are almost 10 kHz apart, and none is at 100 kHz.
    for (peak, allowed) in peaks.iter().zip([5e3, 1e-3, 1e-3]) {
        assert!((peak - 1e5).abs() < allowed, "{}", shown.out);
    }
}

const TWO: &str = "Main\nV1 m 0 3\nR1 m 0 1\n";
const TYPED: &str = "circbyline Typed\ncircbyline V1 q 0 5\ncircbyline R1 q 0 5\ncircbyline .end\n";

#[test]
fn scripts_can_hold_several_circuits() {
    let script = format!(
        "{TYPED}op\necho = $&q\nsetcirc\nsetcirc 2\nalter v1 = 4\nop\necho = $&m\nsetcirc 1\nop\n\
         echo = $&q\nsetcirc 2\nmc_source\nop\necho = $&m\nremcirc\nremcirc\nop\necho = $&m"
    );
    // The copy knows nothing of `alter`. After it is removed the newest is current.
    compare(TWO, &script, &[(5.0, 1e-9), (4.0, 1e-9), (5.0, 1e-9), (3.0, 1e-9), (4.0, 1e-9)]);
    let (_, shown) = run(TWO, &format!("{TYPED}setcirc\nremcirc\nremcirc\nremcirc\nop\nsetcirc 1"));
    assert!(shown.out.ends_with("Current\t1\tTyped\n\t2\tMain\n"), "{}", shown.out);
    let missing = shown.errors.iter().filter(|error| error.contains("no circuit")).count();
    assert_eq!((shown.errors.len(), missing), (3, 3), "{:?}", shown.errors);
    let (_, shown) = run(TWO, "circbyline Bad\ncircbyline R1 a\ncircbyline .end\nop\necho $&m");
    assert_eq!(shown.errors.len(), 1, "{:?}", shown.errors);
    assert!(shown.out.ends_with("3\n"), "the circuit before stays: {}", shown.out);
}

#[test]
fn random_circuits_repeat_only_with_the_same_seed() {
    let values = |options: &str, script: &str| -> Vec<String> {
        let circuit = format!("Random\nI1 0 a 1\nR1 a 0 {{agauss(1k,100,1)}}\n{options}\n");
        let (_, shown) = run(&circuit, &script.replace(';', "\nop\necho = $&a\n"));
        assert_eq!(shown.errors, [""; 0]);
        shown.out.lines().filter(|line| line.starts_with('=')).map(ToOwned::to_owned).collect()
    };
    let changing = values("", ";;reset;mc_source;setseed 3;reset;reset;setseed 3\nmc_source;");
    let [a, same, b, c, unchanged, d, e, again] = &changing[..] else { panic!("{changing:?}") };
    assert_eq!((a, c, d), (same, unchanged, again));
    let mut different = vec![a, b, c, d, e];
    different.sort();
    different.dedup();
    assert_eq!(different.len(), 5, "{changing:?}");
    assert_eq!(values("", ";")[0], *a, "every start gives the same values");
    // The option in the netlist fixes them, as in ngspice.
    let fixed = values(".options seed=4", ";reset;mc_source;setseed 3\nreset;");
    assert!(fixed.iter().all(|value| *value == fixed[0]), "{fixed:?}");
}

const DIGITAL: &str = "Digital\nv1 a 0 pulse(0 1 1n 0.1n 0.1n 5n 10n)\nr1 a 0 1k\n\
     a1 [a] [da] br\n.model br adc_bridge(in_low=0.3 in_high=0.7 rise_delay=0.1n fall_delay=0.1n)\n\
     a2 da db inv\n.model inv d_inverter(rise_delay=0.5n fall_delay=0.3n)\n\
     a3 [db] [ob] dbr\n.model dbr dac_bridge(out_low=0 out_high=2)\nr2 ob 0 1k\n";

/// The levels at the sampled times would say little.
#[test]
fn a_derived_plot_keeps_the_events_of_its_analysis() {
    let (_, plain) = run(DIGITAL, "tran 0.1n 15n\neprint da db\neprvcd da");
    for derived in ["linearize", "linearize a\nfft a", "setplot new"] {
        let (_, shown) =
            run(DIGITAL, &format!("tran 0.1n 15n\n{derived}\neprint da db\neprvcd da"));
        assert_eq!(shown.errors, Vec::<String>::new(), "{derived}");
        let table = |text: &str| text[text.find("Results Data").unwrap()..].to_owned();
        let without_date = |text: String| text.replace(|c: char| c.is_ascii_digit(), "").len();
        assert_eq!(without_date(table(&shown.out)), without_date(table(&plain.out)), "{derived}");
    }
}

/// Not those of the last analysis, whose clock is another one.
#[test]
fn a_derived_plot_shows_the_events_of_its_own_analysis() {
    let events = |script: &str| {
        let (_, shown) = run(DIGITAL, script);
        assert_eq!(shown.errors, Vec::<String>::new(), "{script}");
        shown.out
    };
    let expected = events("tran 0.1n 15n\neprint da");
    for derived in ["linearize", "cutout", "linearize a\nfft a", "linearize a\npsd 1 a"] {
        let shown =
            events(&format!("tran 0.1n 15n\ntran 0.1n 45n\nsetplot tran1\n{derived}\neprint da"));
        assert!(shown.ends_with(&expected), "{derived}: {shown}");
    }
}

#[test]
fn changes_of_digital_nodes_are_listed() {
    let (_, shown) = run(DIGITAL, "tran 0.1n 15n\neprint da db\nedisplay\neprint a\neprint no");
    assert_eq!(shown.errors.len(), 2, "{:?}", shown.errors);
    // The changes are those of ngspice 47. It notices a threshold only at the
    // end of its time step, so its times are up to 35 ps later; these are the
    // exact ones of the straight edges.
    let expected = [
        (0.0, "0", "1"),
        (1.13e-9, "U", "1"),
        (1.17e-9, "1", "1"),
        (1.43e-9, "1", "U"),
        (1.47e-9, "1", "0"),
        (6.23e-9, "U", "0"),
        (6.27e-9, "0", "0"),
        (6.73e-9, "0", "U"),
        (6.77e-9, "0", "1"),
        (1.113e-8, "U", "1"),
        (1.117e-8, "1", "1"),
        (1.143e-8, "1", "U"),
        (1.147e-8, "1", "0"),
    ];
    let rows: Vec<Vec<&str>> = shown
        .out
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>())
        .filter(|words| {
            words.len() == 3 && words[0].contains("e-") || words.first() == Some(&"0.000000000e+00")
        })
        .collect();
    assert_eq!(rows.len(), expected.len(), "{}", shown.out);
    for (row, (time, da, db)) in rows.iter().zip(expected) {
        assert!((row[0].parse::<f64>().unwrap() - time).abs() < 2e-13, "{row:?}");
        assert_eq!(row[1..], [da, db], "{row:?}");
    }
    assert!(shown.out.contains("    da                  : d    ,     7\n"), "{}", shown.out);
}

#[test]
fn real_nodes_are_listed_with_their_numbers() {
    let circuit =
        format!("{DIGITAL}a4 da null x num\n.model num d_to_real(zero=-1.5 one=4 delay=0.2n)\n");
    let (_, shown) = run(&circuit, "tran 0.1n 5n\neprint x db\nedisplay\neprvcd x");
    assert_eq!(shown.errors, [""; 0]);
    assert!(shown.out.contains("0.000000000e+00    -1.500000e+00    1\n"), "{}", shown.out);
    assert!(shown.out.contains("    4.000000e+00    0\n"), "{}", shown.out);
    assert!(shown.out.contains("    x                   : real ,     3\n"), "{}", shown.out);
    assert!(shown.out.contains("$var real 1 ! x $end\n"), "{}", shown.out);
}

#[test]
fn waveform_viewers_get_a_value_change_dump() {
    let (_, shown) = run(DIGITAL, "tran 0.1n 3n\neprvcd da ob");
    assert_eq!(shown.errors, [""; 0]);
    let start = "$timescale 1 fs $end\n$var wire 1 ! da $end\n$var real 1 \" ob $end\n\
                 $enddefinitions $end\n$dumpvars\n0!\nr2 \"\n$end\n#";
    let text = shown.out.split_once("$timescale").unwrap().1;
    assert!(format!("$timescale{text}").starts_with(start), "{text}");
    assert!(text.contains("\nx!\n#") && text.contains("\n1!\n#"), "{text}");
}

#[test]
fn a_dump_has_analog_nodes_at_events_or_at_every_time() {
    let count = |text: &str, code: &str| text.lines().filter(|line| line.ends_with(code)).count();
    let (_, shown) = run(DIGITAL, "tran 0.1n 3n\neprvcd da ob");
    let few = count(&shown.out, " \"");
    let (_, shown) = run(DIGITAL, "tran 0.1n 3n\neprvcd -a -t 10p da ob");
    assert_eq!(shown.errors, [""; 0]);
    let many = count(&shown.out, " \"");
    assert!(few <= count(&shown.out, "!") && many > 2 * few, "{few} {many}");
    assert!(shown.out.contains("$timescale 10 ps $end\n"), "{}", shown.out);
    assert!(shown.out.contains("\n#113\nx!\n"), "{}", shown.out);
    let (_, shown) = run(DIGITAL, "tran 0.1n 3n\neprvcd -t 7 da\neprvcd -b da\neprvcd -t\neprvcd");
    let expected =
        ["`7` is no time scale", "no option `-b`", "no option `-t`", "at least one node"];
    assert_eq!(shown.errors.len(), expected.len(), "{:?}", shown.errors);
    for (error, part) in shown.errors.iter().zip(expected) {
        assert!(error.contains(part), "{error}");
    }
}

/// ngspice 47 writes `z` for every state of high impedance, whatever its level, and `eprint` shows
/// the level that is left.
#[test]
fn an_open_node_is_z_in_a_dump() {
    let circuit = "Three states\nVd d 0 pulse(0 5 1n 1p 1p 10n)\nVe e 0 pulse(0 5 3n 1p 1p 2n)\n\
                   A1 [d e] [dd de] adc\nA2 dd de out tri\n\
                   .model adc adc_bridge(in_low=2 in_high=3 rise_delay=1p fall_delay=1p)\n\
                   .model tri d_tristate(delay=0.5n)\n";
    let (_, shown) = run(circuit, "tran 0.1n 8n\neprvcd de out");
    assert_eq!(shown.errors, [""; 0]);
    let states: String =
        shown.out.lines().filter_map(|line| line.strip_suffix('"')).collect::<Vec<_>>().concat();
    assert_eq!(states, "z1z", "{}", shown.out);
}

#[test]
fn two_ports_are_written_for_other_programs() {
    let folder = std::env::temp_dir().join(format!("ohmic-s2p-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let circuit = "Series resistor\nV1 a 0 dc 0 ac 1 portnum 1\nV2 b 0 dc 0 ac 0 portnum 2\n\
                   R1 a b 50\n";
    let script = format!(
        "cd {}\nwrs2p Early.s2p\nsp lin 2 1meg 2meg\nwrs2p Two.s2p\nwrs2p",
        folder.display()
    );
    let (_, shown) = run(circuit, &script);
    assert_eq!(shown.errors.len(), 1, "{:?}", shown.errors);
    let text = std::fs::read_to_string(folder.join("Two.s2p")).unwrap();
    assert_eq!(text, std::fs::read_to_string(folder.join("s_param.s2p")).unwrap());
    std::fs::remove_dir_all(&folder).unwrap();
    let rows: Vec<Vec<f64>> = text
        .lines()
        .filter(|line| !line.starts_with(['!', '#']))
        .map(|line| line.split_whitespace().map(|word| word.parse().unwrap()).collect())
        .collect();
    assert!(text.contains("# Hz S RI R 50\n"), "{text}");
    assert_eq!(rows.len(), 2);
    // Reflection 1/3 and transmission 2/3.
    for (value, expected) in rows[0][1..].iter().zip([1.0, 0.0, 2.0, 0.0, 2.0, 0.0, 1.0, 0.0]) {
        assert!((value - expected / 3.0).abs() < 1e-9, "{rows:?}");
    }
}

#[test]
fn waveforms_and_model_parameters_can_be_read() {
    let circuit = "Written\nv1 1 0 dc 0.25 pulse(-1 2 3m 4u 5u 6m 7m)\nr1 1 0 1\nd1 1 0 dd\n\
                   .model dd d is={2*temper}f\n.model unused d is=1\n.subckt s a\nd2 a 0 dq\n\
                   .model dq d(is=2e-14)\n.ends\nx1 1 s\n";
    let circuit = circuit.replace("}f", "*1e-15}");
    let script = "op\nlet w = @v1[pulse]\necho = $&length(w)\necho = $&w[2]\n\
                  alter @v1[pulse] = [ 2 5 11n ]\nlet w = @v1[pulse]\necho = $&length(w)\n\
                  echo = $&w[1]\necho = $&@dd[is]\naltermod dd is = 3f\necho = $&@dd[is]\n\
                  echo = $&@x1.dq[is]";
    let expected = [7.0, 3e-3, 3.0, 5.0, 54e-15, 3e-15, 2e-14];
    compare(&circuit, script, &expected.map(|value| (value, 1e-9)));
    assert_eq!(run(&circuit, "op\nprint @v1[sin]\nprint @dd[bv]").1.errors.len(), 2);
}

/// A typed circuit whose script types the same circuit again.
#[test]
fn circuits_that_type_themselves_come_to_an_end() {
    let lines = "1-1 2-5 6-9 10-10 11-21 22-23 24-24 25-25 26-26";
    let script = format!(
        "set d = '$'\nset w = ( T V1 a 0 1 R1 a 0 1 .control foreach r {lines} \
         circbyline {{$d}}w[{{$d}}r] end .endc .end )\nforeach r {lines}\ncircbyline $w[$r]\nend\n\
         echo done"
    );
    let (_, shown) = run(TWO, &script);
    assert_eq!(shown.errors.len(), 1, "{:?}", shown.errors);
    assert!(shown.errors[0].contains("20 levels"), "{:?}", shown.errors);
    assert!(shown.out.ends_with("done\n"), "{}", shown.out);
}

/// A command of the script runs its analysis alone, whatever the netlist asks for.
#[test]
fn periodic_analyses_of_the_netlist_do_not_run_with_a_command() {
    for statement in
        [".pss 100k 50u out 50 3", ".hb 100k 3", ".pnoise v(out) lin 1 1k 1k fund=100k"]
    {
        let circuit = format!("{PULSE}{statement}\n");
        let (_, shown) = run(&circuit, "op\necho $plots");
        assert_eq!((shown.out.trim(), shown.errors.len()), ("const op1", 0), "{statement}");
    }
}

/// The points stay the current plot, and the best ones follow. The source gives
/// 5 mW, which is 0.71 V at the input, and behind 25 ohms 2.5 mW are left.
#[test]
fn a_script_pulls_a_load() {
    let circuit = "pull\nV1 in 0 portnum 1 z0 50 pwr 10m freq 1g\nR1 in 0 50\nE1 s 0 in 0 1\n\
                   Rs s out 25\nV2 out 0 portnum 2 z0 50\n";
    let script = "loadpull v2 v1 rect 3 -0.5 0.1666666666666667 3 -0.2 0.2 fund=1g harmonics=2\n\
                  echo $plots\necho = $&length(pout)\necho = $&loadpull2.points\n\
                  echo = $&loadpull2.pout_max\necho = $&loadpull2.pavs";
    compare(circuit, script, &[(9.0, 0.0), (9.0, 0.0), (2.5e-3, 1e-4), (5e-3, 1e-9)]);
}

/// `tbv1` of LTspice raises the breakdown voltage by a share, wherever it is set.
#[test]
fn an_altered_parameter_keeps_the_meaning_of_the_dialect() {
    let circuit = "Zener\nI1 0 k 1m\nD1 0 k dm\n.model dm d(bv=10 ibv=1m tbv1=1m)\n.temp 127\n\
                   .options dialect=ltspice\n";
    let script = "op\necho = $&v(k)\naltermod dm tbv1 = 2m\nop\necho = $&v(k)";
    compare(circuit, script, &[(11.0, 1e-5), (12.0, 1e-5)]);
}

/// A model in a file, in a folder of its own.
fn model_file(folder: &str, model: &str) -> String {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(folder);
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("part.va");
    std::fs::write(&file, model).unwrap();
    file.display().to_string()
}

fn circuit_with_model(folder: &str) -> String {
    let model = "`include \"disciplines.vams\"\nmodule part(p, n);\ninout p, n;\n\
                 electrical p, n, i;\nparameter real r = 1k;\nparameter real rs = 0;\n\
                 analog begin\nI(p, i) <+ V(p, i) / r;\nif (rs > 0) I(i, n) <+ V(i, n) / rs;\n\
                 else V(i, n) <+ 0;\nend\nendmodule\n";
    let file = model_file(folder, model);
    format!("t\n.hdl \"{file}\"\n.model m part\nI1 0 a 1m\nN1 a 0 m\n")
}

/// Every analysis begins anew, with the parameters that hold then.
#[test]
fn an_altered_model_with_events_forgets_the_last_analysis() {
    let model = "`include \"disciplines.vams\"\nmodule part(p, n);\ninout p, n;\n\
                 electrical p, n;\nparameter real from = 0.5;\ninteger count = 1;\nanalog begin\n\
                 @(cross(V(p) - from, +1)) count = count + 1;\n\
                 @(above($temperature - 330)) count = count + 10;\n\
                 V(n) <+ count;\nend\nendmodule\n";
    let file = model_file("control_events", model);
    let circuit =
        format!("t\n.hdl \"{file}\"\n.model m part\nV1 a 0 sin(0 1 100k)\nN1 a b m\nR1 b 0 1k\n");
    let last = "echo = $&v(b)[length(v(b))-1]";
    let script = format!(
        "tran 0.1u 20u\n{last}\nalter n1 from = 2\ntran 0.1u 20u\n{last}\n\
         alter n1 from = 0.2\ntran 0.1u 30u\n{last}\ndc temp 27 77 25\n{last}\nop\n{last}"
    );
    let exact = [3.0, 1.0, 4.0, 11.0, 1.0].map(|value| (value, 0.0));
    compare(&circuit, &script, &exact);
}

#[test]
fn scripts_change_parameters_of_verilog_a_models() {
    let circuit = circuit_with_model("control_alter");
    let script = "op\necho $&v(a)\nalter n1 r = 2k\nop\necho $&v(a)\naltermod m r = 3k\nop\n\
                  echo $&v(a)";
    let (_, shown) = run(&circuit, script);
    assert_eq!(shown.errors, [""; 0]);
    assert_eq!(shown.out.split_whitespace().collect::<Vec<_>>(), ["1", "2", "2"]);
    // With a series resistance the device has one more node.
    let (_, shown) = run(&circuit, "alter n1 rs = 1");
    assert!(shown.errors[0].contains("only the netlist can do"), "{:?}", shown.errors);
}

/// A script may load the models, and then a netlist that says nothing about them.
#[test]
fn compiled_models_of_a_script_serve_later_netlists() {
    let circuit = circuit_with_model("control_osdi");
    let source = circuit.split('"').nth(1).unwrap();
    let folder = std::path::Path::new(source).parent().unwrap();
    let second = circuit.lines().filter(|line| !line.starts_with(".hdl"));
    let second = second.collect::<Vec<_>>().join("\n");
    std::fs::write(folder.join("second.cir"), format!("{second}\n.op\n.end\n")).unwrap();
    let shown = folder.display();
    let load = |command: &str| format!("{command}\nsource {shown}/second.cir\nop\necho $&v(a)");
    for command in ["pre_osdi", "osdi"] {
        let (_, shown) = run(DIODE, &load(&format!("{command} {shown}/part.osdi")));
        assert_eq!((&shown.errors, &shown.warnings), (&vec![], &vec![]), "{command}");
        // The name of the source comes once, and then the value.
        let [note, value] = shown.out.lines().collect::<Vec<_>>()[..] else {
            panic!("{}", shown.out)
        };
        assert!(note.starts_with("note: ") && note.contains("part.va` gives"), "{note}");
        assert_eq!(value, "1");
    }
    // The netlist with the script warns of a missing source itself, a file with only a script
    // does not.
    let (_, shown_twice) = run(DIODE, &load("osdi nothing.osdi"));
    assert_eq!(shown_twice.warnings, [""; 0]);
    assert!(shown_twice.errors[0].contains("`N` element"), "{:?}", shown_twice.errors);
    // Nobody else tells where a netlist that a script loads was looked for.
    let unused = folder.join("unused.cir");
    std::fs::write(&unused, "t\nR1 a 0 1\n.control\nosdi lib/nothing.osdi\nop\n.endc\n").unwrap();
    let (_, shown) = run(DIODE, &format!("source {}", unused.display()));
    let [warning] = &shown.warnings[..] else { panic!("{:?}", shown.warnings) };
    assert!(warning.contains("searched `") && warning.contains("`verilog-a`"), "{warning}");
    let only = folder.join("only.sp");
    std::fs::write(&only, "* only a script\n.control\nosdi nothing.osdi\n.endc\n").unwrap();
    let (_, shown) = run(DIODE, &format!("source {}", only.display()));
    assert_eq!(shown.errors, [""; 0]);
    let [warning] = &shown.warnings[..] else { panic!("{:?}", shown.warnings) };
    assert!(warning.contains("only.sp:3: ") && warning.contains("`nothing.va`"), "{warning}");
}

/// The numbers are those of ngspice 47, which goes through the same times here.
#[test]
fn an_analysis_waits_while_the_circuit_changes() {
    let circuit = "Charge\nv1 a 0 1\nr1 a b 1k\nc1 b 0 1n\n";
    let script = "stop when time = 1u
stop when time = 2u
tran 10n 5u uic 
echo = $&time[length(time)-1]
echo = $&v(b)[length(time)-1]
alter v1 = 3
resume
echo = $&time[length(time)-1]
echo = $&v(b)[length(time)-1]
alter r1 = 2k
resume
echo = $&time[length(time)-1]
echo = $&v(b)[length(time)-1]
echo = $&vecmin(vecd(time))";
    let one = 1.0 - (-1.0_f64).exp();
    let two = 3.0 - (3.0 - one) * (-1.0_f64).exp();
    let three = 3.0 - (3.0 - two) * (-1.5_f64).exp();
    let script = script.replace("5u uic ", "5u 0 10n uic");
    let (_, shown) = run(circuit, &format!("set csnumprec=12\n{script}"));
    assert_eq!((&shown.errors, &shown.warnings), (&vec![], &vec![]));
    let found: Vec<f64> =
        shown.out.lines().map(|line| line.trim_start_matches("= ").parse().unwrap()).collect();
    for (value, expected) in found.iter().zip([1e-6, one, 2e-6, two, 5e-6, three]) {
        assert!((value - expected).abs() < 1e-4 * expected, "{value} {expected}");
    }
    assert!(found[6] > 0.0, "time goes back");
}

#[test]
fn steps_and_stops_are_listed_and_counted() {
    let script = "stop after 7 when time > 0
stop when nowhere > 1
save v(out)
status
delete 3
step 5
echo $&length(time)
step
echo $&length(time)
resume
echo $&length(time)
delete all
status
dc v1 0 1 1
delete 1";
    let (report, shown) = run(&format!("{PULSE}.tran 0.1u 5u\n"), script);
    let expected = "1    stop after 7 when time > 0
2    stop when nowhere > 1
3    save out
5
6
7
";
    assert_eq!(shown.out, expected);
    assert_eq!(shown.errors.len(), 1, "{:?}", shown.errors);
    assert!(shown.warnings[0].contains("no result `nowhere`"), "{:?}", shown.warnings);
    assert_eq!(report.errors, 1);
}

/// ngspice 47 leaves the current out without a message. Here it is measured, as `.save i(r1)` does.
#[test]
fn a_script_saves_the_current_through_any_element() {
    let circuit = format!("{PULSE}X1 out 0 load\n.subckt load a b\nR1 a b 1k\n.ends\n");
    let script = "set numdgt=3
save i(r1) i(r.x1.r1)
op
print i(r1) i(x1.r1)
ac lin 1 1 1
print mag(i(r1))
delete all
op
print i(r1)";
    let (_, shown) = run(&circuit, script);
    assert_eq!(shown.warnings, Vec::<String>::new());
    let expected = "i(r1) = 5.000e-04\ni(x1.r1) = 5.000e-04\nmag(i(r1)) = 5.000e-04\n";
    assert_eq!(shown.out, expected);
    // Without the request, there is none.
    assert_eq!(shown.errors.len(), 1, "{:?}", shown.errors);
    // One that is not there is named once.
    let (report, shown) = run(&circuit, "save i(r9) v(out)\nop\nop\nprint out");
    assert_eq!(report.errors, 0, "{:?}", shown.errors);
    assert_eq!(shown.warnings.len(), 1, "{:?}", shown.warnings);
    assert!(shown.warnings[0].contains("r9"), "{:?}", shown.warnings);
    // Names can have most characters, as in a netlist.
    let circuit = format!("{PULSE}R/2 out 0 1k\nR~3|a out 0 1k\n");
    let (_, shown) = run(&circuit, "save i(r/2) i(r~3|a)\nop\ndisplay");
    assert_eq!((&shown.errors, &shown.warnings), (&vec![], &vec![]));
    assert!(shown.out.contains("r/2#branch"), "{}", shown.out);
    let (_, shown) = run(PULSE, "save i(r1,out) i(r1=x) v(out)\nop\nprint out");
    assert_eq!((shown.errors.len(), shown.warnings.len()), (0, 2), "{:?}", shown.warnings);
}

/// What waits goes on with the currents that it began with, also in another script.
/// ngspice 47 says nothing, unless nothing at all is left: then it does not run the analysis.
#[test]
fn a_script_hears_of_saved_nodes_that_do_not_exist() {
    let script = "save v(nonode) V(OUT) onoise_spectrum @r1[i] i(r1)\nop\ndelete all\n\
                  save wrong\ntran 1u 2u\nprint out";
    let (_, shown) = run(PULSE, script);
    let warning = "`save` has kept nothing of `nonode`, `onoise_spectrum`, `wrong`: no analysis \
                   had a node or a result of this name";
    assert_eq!((&shown.errors[..], &shown.warnings[..]), (&[][..], &[warning.to_owned()][..]));
    // What one analysis lacks can come from another.
    let script = "save out onoise_spectrum all\nop\nnoise v(out) v1 dec 1 1 10";
    assert_eq!(run(PULSE, script).1.warnings, [""; 0]);
}

#[test]
fn saved_currents_outlast_a_pause() {
    let folder = std::env::temp_dir().join(format!("ohmic-currents-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("circuit.cir"), format!("{PULSE}.end\n")).unwrap();
    let place = folder.display();
    let first = format!(
        "cd {place}\nsave i(r1)\nstop after 5\ntran 0.1u 5u\nsnsave a.snap\n\
         save i(c1)\ndelete 2\nresume\nprint i(r1)[length(time)-1]"
    );
    let (_, shown) = run(PULSE, &first);
    assert_eq!((&shown.errors, &shown.warnings), (&vec![], &vec![]));
    let second = format!(
        "cd {place}\nsave i(r1)\nsnload circuit.cir a.snap\nresume\nprint i(r1)[length(time)-1]"
    );
    let (_, again) = run(PULSE, &second);
    assert_eq!((&again.errors, &again.warnings), (&vec![], &vec![]));
    assert_eq!(shown.out, again.out);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A step of nothing but time gives what the analysis gives without a pause.
#[test]
fn a_pause_changes_nothing_by_itself() {
    let plain = "tran 0.1u 5u\necho = $&length(time)\necho = $&mean(v(out))";
    let paused = "stop when v(out) > 1\nstop when v(out) > 2\ntran 0.1u 5u\nresume\nresume
delete all\nresume\necho = $&length(time)\necho = $&mean(v(out))";
    assert_eq!(run(PULSE, plain).1.out, run(PULSE, paused).1.out);
}

/// A `stop` that is new after a pause, and corners of a source that has changed since. The pause is
/// at a point (`after`), where the analysis has the next corner in mind already, or at a time.
#[test]
fn what_a_script_adds_during_a_pause_is_hit() {
    let circuit = "Charge\nv1 a 0 pulse(0 1 40u 1u 1u 100u 200u)\nr1 a b 1k\nc1 b 0 1n\n";
    for first in ["stop after 20", "stop when time = 10u"] {
        let script = format!(
            "set csnumprec=12\n{first}\ntran 1u 60u\nlet begun = time[length(time)-1]
alter @v1[pulse] = [ 0 1 23.4567u 1u 1u 100u 200u ]
stop when time = 17.6543u\nresume\necho $&time[length(time)-1]\ndelete all\nresume
let far = vecmin(abs(time - 23.4567u))\necho $&far $&time[length(time)-1]"
        );
        let (_, shown) = run(circuit, &script);
        assert_eq!((&shown.errors, &shown.warnings), (&vec![], &vec![]), "{first}");
        let found: Vec<f64> = shown.out.split_whitespace().map(|v| v.parse().unwrap()).collect();
        assert_eq!(found[0], 17.6543e-6, "{first}: {found:?}");
        assert!(found[1] < 1e-15 && found[2] == 60e-6, "{first}: {found:?}");
    }
}

/// No program sets a source while a script runs, whether the analysis pauses or not.
#[test]
fn a_script_hears_of_external_sources() {
    let circuit = "Pin\nv1 a 0 dc 2 external\nr1 a 0 1k\n";
    for script in [
        "tran 1u 10u",
        "stop when time = 5u\ntran 1u 10u",
        "stop when time = 5u\ntran 1u 10u\nresume",
    ] {
        let (_, shown) = run(circuit, script);
        let count = shown.warnings.iter().filter(|text| text.contains("no program")).count();
        assert_eq!(count, 1, "{script}: {:?}", shown.warnings);
    }
}

#[test]
fn a_script_may_end_while_an_analysis_waits() {
    let (_, shown) = run(PULSE, "stop when time = 1u\ntran 0.1u 5u");
    assert!(shown.warnings[0].contains("still waits at 1e-6 s"), "{:?}", shown.warnings);
    let (_, shown) = run(PULSE, "resume");
    assert!(shown.errors[0].contains("no analysis waits"), "{:?}", shown.errors);
}

/// `step` then begins anew, as in ngspice.
#[test]
fn a_reset_ends_what_waits() {
    let circuit = format!("{PULSE}.tran 0.1u 5u\n");
    let (_, shown) = run(&circuit, "stop when time = 1u\nrun\nreset\nstep 3\necho $&length(time)");
    assert!(shown.out.ends_with("\n3\n"), "{}", shown.out);
    assert_eq!(shown.errors, [""; 0]);
    let (_, shown) = run(&circuit, "stop when time = 1u\nrun\nreset");
    assert!(!shown.warnings.iter().any(|text| text.contains("waits")), "{:?}", shown.warnings);
}

/// The numbers are those of ngspice 47, which moves the first frequency to a multiple of the step
/// and is wrong if the time is no multiple of `1/step`.
#[test]
fn a_spectrum_at_chosen_frequencies() {
    let circuit = "Wave\nv1 a 0 sin(0.5 1 1meg)\nr1 a 0 1k\n";
    let script = "tran 10n 4u 0 10n\nlinearize a\nlet r = time/4u\nset specwindow=none
spec 0 3meg 0.5meg a r
echo $&mag(a[0]) $&mag(a[2]) $&ph(a[2]) $&mag(r[0]) $&mag(r[2]) $&ph(r[2])
setplot tran2\nset specwindow=hanning\nspec 0 3meg 0.5meg a r
echo $&mag(a[0]) $&mag(a[2]) $&mag(r[0]) $&mag(r[1]) $&mag(r[3]) $&length(r)
setplot tran2\nspec 0 90meg 0.5meg a\nspec 0 3meg 1k a\nspec 1 2";
    let (_, shown) = run(circuit, script);
    let found: Vec<f64> = shown.out.split_whitespace().map(|word| word.parse().unwrap()).collect();
    let expected = [
        0.5,
        0.9996021,
        1.570793,
        0.50125,
        0.07959056,
        -1.53938,
        0.5,
        0.9996021,
        0.5,
        0.05305165,
        0.001515761,
        7.0,
    ];
    assert_eq!(found.len(), expected.len());
    for (value, expected) in found.iter().zip(expected) {
        assert!((value - expected).abs() < 1e-4 * expected.abs(), "{value} {expected}");
    }
    assert_eq!(shown.errors.len(), 3, "{:?}", shown.errors);
}

#[test]
fn node_voltages_become_initial_conditions() {
    let folder = std::env::temp_dir().join(format!("ohmic-wrnodev-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("Start.txt");
    let script = format!("op\nwrnodev {}\nac dec 1 1 10\nwrnodev x.txt", file.display());
    let (_, shown) = run("Divider\nv1 in 0 4\nr1 in out 1k\nr2 out 0 1k\n", &script);
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(text.ends_with(".ic v(in) = 4e0\n.ic v(out) = 2e0\n"), "{text}");
    assert!(shown.errors[0].contains("needs `op` or `tran`"), "{:?}", shown.errors);
}

#[test]
fn a_removed_circuit_can_be_built_again() {
    let script = "remcirc\nmc_source\nop\necho $&v(b)\nremcirc\nop";
    let (_, shown) = run("Divider\nv1 a 0 4\nr1 a b 1k\nr2 b 0 1k\n", script);
    assert_eq!((shown.out.as_str(), shown.errors.len()), ("2\n", 1), "{:?}", shown.errors);
}

/// ngspice reads these without quotes, too.
#[test]
fn a_choice_needs_no_quotes_as_a_resistance() {
    let circuit = "Choice\n.param p=1k\nv1 a 0 1\nr1 a b 1k
r2 b 0 R = (time<1 ? {p} : time<2 ? {p/2} : {2*p})\nr3 a c 1k\nr4 c 0 r = v(a) > 2 ? 1k : {3*p}\n";
    let (_, shown) = run(circuit, "op\necho $&v(b) $&v(c)");
    assert_eq!(shown.out, "0.5 0.75\n", "{:?}", shown.errors);
}

#[test]
fn a_script_finds_files_in_the_folders_of_sourcepath() {
    let folder = std::env::temp_dir().join(format!("ohmic-sourcepath-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("more.txt"), "*ng_script\n.control\necho found\n.endc\n").unwrap();
    let script =
        format!("setcs sourcepath = ( $sourcepath {} )\nsource more.txt", folder.display());
    let (_, shown) = run(PULSE, &script);
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(shown.out, "found\n", "{:?}", shown.errors);
}

/// A model that draws a random number each microsecond goes on with the next one after a pause.
#[test]
fn a_pause_uses_up_no_random_number() {
    let model = "`include \"disciplines.vams\"\nmodule noisy(a);\ninout a;\nelectrical a;\n\
                 integer s = 3; real x;\nanalog begin\n\
                 @(timer(0, 1u)) x = $rdist_normal(s, 0, 1);\nV(a) <+ x;\nend\nendmodule\n";
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("noisy.va");
    std::fs::write(&path, model).unwrap();
    let circuit =
        format!("Noise\n.hdl \"{}\"\n.model own noisy\nN1 a own\nR1 a 0 1k\n", path.display());
    let samples = "foreach at 0.5u 1.5u 2.5u 3.5u 4.5u\nmeas tran x find v(a) at=$at\n\
                   echo = $&x\nend";
    let whole = run(&circuit, &format!("tran 0.1u 5u\n{samples}")).1;
    let paused = "stop when time = 1.23u\nstop when time = 3u\ntran 0.1u 5u\nresume\nresume";
    let parts = run(&circuit, &format!("{paused}\n{samples}")).1;
    let values = |shown: &Shown| -> Vec<String> {
        assert_eq!(shown.errors, [""; 0]);
        shown.out.lines().filter(|line| line.starts_with("= ")).map(str::to_owned).collect()
    };
    let mut different = values(&whole);
    assert_eq!(different, values(&parts));
    different.dedup();
    assert_eq!(different.len(), 5, "{different:?}");
}

const STAGE: &str = "Stage
V1 d 0 5
V2 g 0 1.5
.model nm nmos level=1 vto=0.5
.model rm r rsh=10
R1 d o 1k
M1 o g 0 0 nm w=10u l=1u
X1 d o sub
.subckt sub p q
Rs p q rm l=5u w=1u
.ends
";

/// What `show` prints: the values behind each name, table by table.
fn rows(text: &str) -> Vec<(String, Vec<String>)> {
    let row = |line: &str| {
        let mut words = line.split_whitespace().map(str::to_owned);
        Some((words.next()?, words.collect()))
    };
    text.lines()
        .filter(|line| line.starts_with("  ") || line.starts_with(" r"))
        .filter_map(row)
        .collect()
}

fn row(text: &str, name: &str) -> Vec<String> {
    let found = rows(text).into_iter().find(|(known, _)| known == name);
    found.unwrap_or_else(|| panic!("no `{name}` in\n{text}")).1
}

#[test]
fn show_lists_quantities_of_devices() {
    let (_, shown) = run(STAGE, "op\nshow r : resistance p\nprint @r1[p]");
    assert_eq!(shown.errors, [""; 0]);
    assert_eq!(row(&shown.out, "device"), ["r1", "x1.rs"]);
    assert_eq!(row(&shown.out, "model"), ["-", "rm"]);
    assert_eq!(row(&shown.out, "resistance"), ["1000", "50"]);
    let power = shown.out.split("@r1[p] = ").nth(1).unwrap().trim().parse::<f64>().unwrap();
    let listed = row(&shown.out, "p")[0].parse::<f64>().unwrap();
    assert!((listed / power - 1.0).abs() < 1e-5);
}

#[test]
fn show_chooses_devices_by_letter_name_and_model() {
    let devices = |what: &str| {
        let (_, shown) = run(STAGE, &format!("op\nshow {what}"));
        assert_eq!(shown.errors, [""; 0], "{what}");
        let named = rows(&shown.out).into_iter().filter(|(name, _)| name == "device");
        named.flat_map(|(_, devices)| devices).collect::<Vec<_>>()
    };
    assert_eq!(devices("m1"), ["m1"]);
    assert_eq!(devices("#rm"), ["x1.rs"]);
    assert_eq!(devices("r.x1.rs"), ["x1.rs"]);
    assert_eq!(devices("v m"), ["m1", "v1", "v2"]);
    assert_eq!(devices(""), ["m1", "r1", "x1.rs", "v1", "v2"]);
    assert_eq!(devices("all"), devices(""));
    assert_eq!(devices("m1 : gm , r1 : i"), ["m1", "r1"]);
}

#[test]
fn show_tells_what_a_device_does_not_have() {
    let (_, shown) = run(STAGE, "op\nshow r1 : gm\nshow r1 : + v\nshow r7");
    assert_eq!(row(&shown.out, "gm"), ["?????????"]);
    assert_eq!(row(&shown.out, "v").len(), 1);
    assert!(shown.errors[0].contains("no device or model fits `r7`"), "{:?}", shown.errors);
}

#[test]
fn showmod_lists_the_parameters_of_the_netlist() {
    let (_, shown) = run(STAGE, "altermod nm vto = 0.6\nop\nshowmod m1\nshowmod #rm : rsh");
    assert_eq!(shown.errors, [""; 0]);
    assert_eq!(row(&shown.out, "vto"), ["0.6"]);
    assert_eq!(row(&shown.out, "type"), ["nmos"]);
    assert_eq!(row(&shown.out, "rsh"), ["10"]);
}

#[test]
fn inventory_counts_devices() {
    let (_, shown) = run(STAGE, "inventory");
    assert_eq!(
        shown.out,
        "Circuit Inventory\nMOSFET, level 1: 1\nResistor: 2\nVoltage source: 2\n"
    );
}

/// Every quantity that `devhelp` lists for these devices is one that `show` knows.
#[test]
fn devhelp_lists_what_show_knows() {
    let (_, shown) =
        run(STAGE, "devhelp\ndevhelp -csv resistor\ndevhelp m gm\ndevhelp zz\ndevhelp r q");
    assert!(shown.out.contains("mosfet       MOSFET\n"), "{}", shown.out);
    assert!(shown.out.contains("gm           Transconductance\n"), "{}", shown.out);
    assert_eq!(shown.errors.len(), 2, "{:?}", shown.errors);
    let names = shown.out.split("resistor,Resistor\n").nth(1).unwrap().lines();
    for name in names.filter_map(|line| line.split_once(',')).map(|(name, _)| name) {
        let (_, shown) = run(&STAGE.replace("o 1k", "o 1k ac=2"), &format!("op\nshow r1 : {name}"));
        assert_ne!(row(&shown.out, name), ["?????????"], "{name}");
    }
}

/// `print` finds what `.probe` adds by the names of ngspice.
#[test]
fn results_of_probe_have_the_names_of_ngspice() {
    let circuit = "Probes\nV1 a 0 1\nR1 a b 1k\nR2 b 0 1k\nM1 a b 0 0 nm\n\
                   .model nm nmos vto=0.3\n.probe i(r1) i(m1,d) p(r1) vd(r1) vd(m1:d:g)\n";
    compare(
        circuit,
        "op\necho = $&r1#branch\nlet x=m1:d#branch\necho = $&x\nlet x=r1:power\necho = $&x\n\
         echo = $&vd_r1\nlet x=vd_m1:d:g\necho = $&x\nlet x=i(m1,d)\necho = $&x",
        &[
            (5e-4, 1e-9),
            (4.00001e-7, 1e-6),
            (2.5e-4, 1e-9),
            (0.5, 1e-9),
            (0.5, 1e-9),
            (4.00001e-7, 1e-6),
        ],
    );
}

#[test]
fn trace_prints_every_point() {
    let (_, shown) = run(
        PULSE,
        "trace v(out)\nstatus\ntran 1u 5u\nprint length(time)\ndelete 1\nop\ntrace v(zz)\nop",
    );
    assert_eq!(shown.errors, [""; 0]);
    assert!(shown.out.starts_with("1    trace v(out)\n"), "{}", shown.out);
    let traced = shown.out.lines().filter(|line| line.starts_with("time: ")).count();
    let count = shown.out.split("length(time) = ").nth(1).unwrap().lines().next().unwrap();
    assert_eq!(traced as f64, count.parse::<f64>().unwrap());
    assert!(shown.warnings.iter().any(|text| text.contains("no `v(zz)`")), "{:?}", shown.warnings);
}

#[test]
fn autostop_works_in_scripts() {
    let circuit = format!("{PULSE}.option autostop\n.meas tran half when v(out)=2.5 rise=1\n");
    let (_, shown) = run(&circuit, "tran 10n 20u\nif time[length(time)-1] < 2u\necho early\nend");
    assert_eq!(shown.out, "early\n");
}

/// A script that saves an analysis, and another one, as in another process, that goes on with it.
#[test]
fn a_snapshot_goes_on_in_another_script() {
    let folder = std::env::temp_dir().join(format!("ohmic-snapshot-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let netlist = folder.join("circuit.cir");
    std::fs::write(&netlist, format!("{PULSE}.tran 1u 40u\n.end\n")).unwrap();
    let place = folder.display();
    let circuit = format!("{PULSE}.tran 1u 40u\n");
    let show = "print length(time) v(out)[length(time)-1]\n";
    let (_, first) = run(
        &circuit,
        &format!(
            "set numdgt=16\ncd {place}\nstop when time > 5u\nrun\nsnsave a.snap\nprint length(time)\ndelete all\nresume\n{show}"
        ),
    );
    assert_eq!(first.errors, [""; 0]);
    let load = format!("set numdgt=16\ncd {place}\nsnload circuit.cir a.snap\n");
    let (_, second) = run("test\n", &format!("{load}resume\n{show}"));
    assert_eq!(second.errors, [""; 0]);
    let value = |text: &str| text.lines().last().unwrap().to_owned();
    assert_eq!(value(&first.out), value(&second.out));
    let counts: Vec<f64> = [&first.out, &second.out]
        .iter()
        .flat_map(|text| text.lines().filter_map(|line| line.strip_prefix("length(time) = ")))
        .map(|count| count.parse().unwrap())
        .collect();
    assert_eq!(counts[0] + counts[2], counts[1], "{counts:?}");

    let (_, both) = run(
        &circuit,
        &format!(
            "cd {place}\nstop after 9\nrun\ndelete all\nsnload circuit.cir a.snap\nresume\nprint time[0] gt 5u"
        ),
    );
    assert_eq!((both.out.as_str(), both.errors.len()), ("time[0] gt 5u = 1.000000e+00\n", 0));

    // Also an analysis of the script.
    let (_, shown) = run(&circuit, &format!("cd {place}\nstop after 9\ntran 1u 9u\nsnsave b.snap"));
    assert_eq!(shown.errors, [""; 0]);
    let (_, shown) = run(
        "test\n",
        &format!("{load}snload circuit.cir b.snap\nresume\nprint time[length(time)-1]"),
    );
    assert_eq!(shown.errors, [""; 0]);
    assert!(shown.out.contains("9.0000"), "{}", shown.out);

    for (text, problem) in [
        ("snsave c.snap".to_owned(), "pause it first"),
        ("snload circuit.cir circuit.cir\nresume".to_owned(), "no snapshot"),
        ("snload circuit.cir none".to_owned(), "cannot read"),
        ("snload circuit.cir".to_owned(), "expected"),
        ("stop after 5\nrun\nalter r1=5\nsnsave c.snap".to_owned(), "has changed"),
        ("alter r1=5\nstop after 5\nrun\nsnsave c.snap".to_owned(), "`alter` changed `r1`"),
        ("stop after 5\nrun\nsnsave circuit.cir/x".to_owned(), "cannot write"),
    ] {
        let (_, shown) = run(&circuit, &format!("cd {place}\n{text}"));
        assert!(shown.errors.iter().any(|e| e.contains(problem)), "{text}: {:?}", shown.errors);
    }
    assert!(!folder.join("c.snap").exists());
    let bytes = std::fs::read(folder.join("a.snap")).unwrap();
    let end = bytes.iter().position(|byte| *byte == b'\n').unwrap();
    let first = format!("Ohmic transient analysis 1 {} ", usize::MAX);
    std::fs::write(folder.join("many.snap"), [first.as_bytes(), &bytes[end..]].concat()).unwrap();
    let (_, shown) =
        run("test\n", &format!("cd {place}\nsnload circuit.cir many.snap\nstop after 5\nresume"));
    assert_eq!(shown.errors, [""; 0]);
    for line in [
        "",
        "Ohmic transient analysis 1 5 \n",
        "Ohmic transient analysis 9 5 \n",
        "Ohmic transient analysis 99999999999999999999 5 \n",
        "Ohmic transient analysis 1 5 op\n",
        "Ohmic transient analysis 1 5 tran\n",
        "Ohmic transient analysis 1 5 tran 1u\n",
    ] {
        std::fs::write(folder.join("bad.snap"), line).unwrap();
        let script = format!("cd {place}\nsnload circuit.cir bad.snap\nresume");
        let (_, shown) = run(&circuit, &script);
        assert_eq!(shown.errors.len(), 2, "{line}: {:?}", shown.errors);
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Noise of `R1`, whose value is 2 kOhm at the operating point, against that of a plain resistor.
#[test]
fn resistors_given_by_expressions_can_have_noise() {
    let noise = |r1: &str, before: &str| {
        let circuit = format!("Noise\nv1 a 0 dc 1 ac 1\n{r1}\nr2 b 0 1k noisy=0\n");
        let script =
            format!("{before}\nnoise v(b) v1 dec 1 1k 1k\nsetplot noise1\necho $&onoise_spectrum");
        let (_, shown) = run(&circuit, &script);
        assert_eq!(shown.errors, [""; 0], "{r1}");
        shown.out.trim().parse::<f64>().unwrap()
    };
    let plain = noise("r1 a b 2k", "");
    let near = |value: f64| (value - plain).abs() < 1e-3 * plain;
    let varying = "r1 a b r='1k*(1+v(a))'";
    assert_eq!(noise(varying, ""), 0.0);
    assert!(near(noise(&format!("{varying} noisy=1"), "")));
    assert!(near(noise(varying, "set enable_noisy_r")));
    assert_eq!(noise(varying, "set enable_noisy_r\nunset enable_noisy_r"), 0.0);
    assert_eq!(noise(&format!("{varying} noisy=0"), "set enable_noisy_r"), 0.0);
    // One that depends on the frequency, and one without a voltage.
    assert!(near(noise("r1 a b r='1k*(1+v(a)*hertz/1000)' noisy=1", "")));
    assert!(near(noise(&format!("{varying} noisy=1\nv3 c 0 -1"), "alter v1 dc = 1")));
    let quiet = "r1 a b r='2k+v(a)' noisy=1";
    assert!(near(noise(quiet, "alter v1 dc = 0")));
}

#[test]
fn noise_over_time_can_be_switched_off() {
    let script = "tran 1n 20n\necho $&maximum(a)\nset notrnoise\ntran 1n 20n\necho $&maximum(a)
source_is_kept = 1\nunset notrnoise\ntran 1n 20n\necho $&maximum(a)";
    let script = script.replace("source_is_kept = 1\n", "");
    let (_, shown) = run("Noise\nv1 a 0 dc 1 trnoise(1 1n 0 0)\nr1 a 0 1k\n", &script);
    assert_eq!(shown.errors, [""; 0]);
    let values: Vec<f64> = shown.out.lines().map(|line| line.parse().unwrap()).collect();
    assert!(values[0] > 1.5 && values[1] == 1.0 && values[2] > 1.5, "{values:?}");
}

#[test]
fn models_can_come_from_a_file() {
    let folder = std::env::temp_dir().join(format!("ohmic-altermod-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let text = "title .model dm d(is=1)\n.param zz=2e-13\n.model dm d(is=1e-12)\n\
                .model dn d(is=zz\n+ n=1.1)\n.model dw npn(bf=3)\n.model dl d(level=3)\n";
    std::fs::write(folder.join("More.txt"), text).unwrap();
    let circuit = "Models\nv1 a 0 1\nd1 a 0 dm\nd2 a 0 dn\nd3 a 0 dw\nd4 a 0 dl\nx1 a s
.subckt s a\nd1 a 0 dn\n.model dn d(is=5e-15)\n.ends\n.model dm d(is=1e-14 n=1.2)
.model dn d(is=1e-15)\n.model dw d\n.model dl d\n";
    let place = folder.display();
    let script = format!(
        "cd {place}\naltermod dm dn file = More.txt\nop
echo $&@dm[is] $&@dm[n] $&@dn[is] $&@dn[n]\naltermod x1:dn file More.txt\nop\necho $&@d.x1.d1[i]
reset\necho $&@dm[is]"
    );
    let (_, shown) = run(circuit, &script);
    assert_eq!(shown.errors, [""; 0]);
    let lines: Vec<&str> = shown.out.lines().collect();
    assert_eq!(lines[0], "1E-12 1.2 2E-13 1.1");
    assert!(lines[1].parse::<f64>().unwrap() > 0.0);
    assert_eq!(*lines.last().unwrap(), "1E-14");
    for (model, problem) in [
        ("dw file More.txt", "another type"),
        ("dl file More.txt", "another type or level"),
        ("dq file More.txt", "no element uses"),
        ("dm file none.txt", "cannot read"),
    ] {
        let (_, shown) = run(circuit, &format!("cd {place}\naltermod {model}"));
        assert!(shown.errors[0].contains(problem), "{model}: {:?}", shown.errors);
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn rusage_counts_the_work_of_the_analyses() {
    let script = "tran 1u 20u\nrusage equations accept totiter temp\nrusage space time";
    let (_, shown) = run(PULSE, script);
    let number = |name: &str| -> f64 {
        let line = shown.out.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(" = "));
        line.unwrap_or_else(|| panic!("no {name} in {}", shown.out)).parse().unwrap()
    };
    assert!(number("Circuit equations") >= 3.0);
    assert!(number("Accepted timepoints") > 20.0);
    assert!((number("Operating temperature") - 27.0).abs() < 1e-9);
    assert!(number("Total analysis time (seconds)") > 0.0);
    assert_eq!(shown.errors, [""; 0]);
    assert!(shown.warnings.iter().any(|warning| warning.contains("rusage totiter")));
    let (_, shown) = run(PULSE, "rusage nonsense");
    assert!(shown.errors[0].contains("nonsense"), "{:?}", shown.errors);
}

#[test]
fn deftype_adds_a_type_for_settype() {
    let script = "op\ndeftype v apples ap\nlet c = 1\nsettype apples c\ndisplay c";
    let (_, shown) = run(PULSE, script);
    assert_eq!(shown.errors, [""; 0]);
    assert!(shown.out.contains(": apples, real, 1 long"), "{}", shown.out);
    let (_, shown) = run(PULSE, "deftype p mine tran*");
    assert_eq!(shown.errors.len(), 1);
}

#[test]
fn a_gaussian_window_takes_its_order() {
    let script = "tran 20n 10.22u 0 20n\nlinearize\nset specwindow=gaussian\n\
                  set specwindoworder=ORDER\nfft v(in)\nlet m = mag(v(in))[3]\necho = $&m";
    let at = |order: &str| {
        let (_, shown) = run(DIODE, &script.replace("ORDER", order));
        (shown.out, shown.errors)
    };
    let ((narrow, none), (wide, _)) = (at("2"), at("6"));
    assert_eq!(none, [""; 0]);
    assert_ne!(narrow, wide);
    assert!(at("9").1[0].contains("from 2 to 8"));
}

#[test]
fn wrdata_can_put_one_space_between_columns() {
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("onespace.data");
    let script = format!("set wr_onespace\ndc v1 0 1 0.5\nwrdata {} v(in)", path.display());
    let (_, shown) = run(PULSE, &script);
    assert_eq!(shown.errors, [""; 0]);
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.lines().count(), 3, "{text}");
    assert!(text.lines().all(|line| line.split(' ').count() == 2), "{text}");
}
