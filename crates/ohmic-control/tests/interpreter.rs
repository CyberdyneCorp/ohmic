//! Runs scripts on a simulator that only notes what it is asked to do.

#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::path::{Path, PathBuf};

use ohmic_base::{CancelToken, Dialect};
use ohmic_control::{
    Console, Ending, Interpreter, Line, Outcome, Permissions, Place, Report, Script, Simulator,
    WriteAccess,
};
use ohmic_results::{Openings, Quantity, Table, TableInfo, Variable};

/// A simulator whose every analysis gives `v(out)` = 0, 1, 4, 9 at 0 to 3 s.
#[derive(Default)]
struct Notes {
    asked: Vec<String>,
    /// What every analysis warns of.
    trouble: Option<String>,
    deck: PathBuf,
}

impl Notes {
    fn result(&self) -> Outcome {
        let variable = |name: &str, quantity| Variable { name: name.to_owned(), quantity };
        let info = TableInfo {
            analysis: "tran",
            title: "Fake".to_owned(),
            complex: false,
            variables: vec![
                variable("time", Quantity::Time),
                variable("v(out)", Quantity::Voltage),
            ],
        };
        let columns = vec![vec![0.0, 1.0, 2.0, 3.0], vec![0.0, 1.0, 4.0, 9.0]];
        Outcome {
            tables: vec![Table { info, columns, complete: true, openings: Openings::default() }],
            transient: Some([0.5, 0.0, 3.0]),
            ..Outcome::default()
        }
    }
}

impl Simulator for Notes {
    fn title(&self) -> String {
        "Fake".to_owned()
    }

    fn files(&self) -> Vec<PathBuf> {
        vec![self.deck.clone()]
    }

    fn listing(&self) -> Vec<String> {
        vec!["Fake".to_owned(), ".end".to_owned()]
    }

    fn constants(&mut self) -> Vec<(String, f64)> {
        vec![("shared".to_owned(), 42.0)]
    }

    fn run_netlist(&mut self) -> Outcome {
        self.asked.push("run".to_owned());
        self.result()
    }

    fn analyze(&mut self, statement: &str) -> Outcome {
        self.asked.push(statement.to_owned());
        if statement.contains("bad") { Outcome::failed("it is bad") } else { self.result() }
    }

    fn alter(
        &mut self,
        device: &str,
        parameter: Option<&str>,
        values: &[f64],
    ) -> Result<(), String> {
        self.asked.push(format!("alter {device} {parameter:?} {values:?}"));
        Ok(())
    }

    fn alter_model(&mut self, model: &str, parameter: &str, value: f64) -> Result<(), String> {
        self.asked.push(format!("altermod {model} {parameter} {value}"));
        Ok(())
    }

    fn alter_parameter(&mut self, name: &str, value: f64) -> Result<(), String> {
        self.asked.push(format!("alterparam {name} {value}"));
        Ok(())
    }

    fn alter_subcircuit(&mut self, name: &str, parameter: &str, value: f64) -> Result<(), String> {
        self.asked.push(format!("alterparam {name} {parameter} {value}"));
        Ok(())
    }

    fn set_option(&mut self, name: &str, value: Option<&str>) -> Result<Option<String>, String> {
        self.asked.push(format!("option {name} {value:?}"));
        Ok((name == "noinit").then(|| "it has no effect".to_owned()))
    }

    fn reset(&mut self) -> Result<(), String> {
        self.asked.push("reset".to_owned());
        Ok(())
    }

    fn set_seed(&mut self, seed: u64) {
        self.asked.push(format!("seed {seed}"));
    }

    fn written(&mut self, _: &str, parameter: &str) -> Option<Vec<f64>> {
        (parameter == "pulse").then(|| vec![1.0, 2.0])
    }

    fn device(&mut self, device: &str, quantity: &str) -> Result<Vec<f64>, String> {
        if device == "r1" { Ok(vec![5.0]) } else { Err(format!("no {quantity} of {device}")) }
    }

    fn take_warnings(&mut self) -> Vec<String> {
        self.trouble.iter().cloned().collect()
    }

    fn set_dialect(&mut self, dialect: Dialect) {
        self.asked.push(format!("dialect {dialect}"));
    }

    fn load(&mut self, path: &Path) -> Result<Vec<Line>, String> {
        Err(format!("cannot load {}", path.display()))
    }

    fn load_text(&mut self, _: &Path, text: String) -> Result<Vec<Line>, String> {
        self.asked.push(format!("text {text:?}"));
        Ok(Vec::new())
    }

    fn copy_circuit(&mut self) -> Result<(), String> {
        self.asked.push("copy".to_owned());
        Ok(())
    }

    fn circuits(&self) -> (Vec<String>, usize) {
        (vec!["New".to_owned(), "Fake".to_owned()], 1)
    }

    fn choose_circuit(&mut self, index: usize) -> Result<(), String> {
        self.asked.push(format!("choose {index}"));
        Ok(())
    }

    fn remove_circuit(&mut self) -> Result<(), String> {
        self.asked.push("remove".to_owned());
        Ok(())
    }
}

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

fn lines(text: &str) -> Vec<Line> {
    text.lines()
        .enumerate()
        .map(|(at, text)| Line {
            text: text.to_owned(),
            place: Place { file: "s".into(), line: at + 1 },
        })
        .collect()
}

/// Lets scripts write their files into the folders of the tests.
fn anywhere() -> Permissions {
    Permissions { writes: WriteAccess::anywhere(), ..Permissions::default() }
}

fn run_on(notes: &mut Notes, text: &str, permissions: Permissions) -> (Report, Shown) {
    let mut shown = Shown::default();
    let cancel = CancelToken::default();
    let report =
        Interpreter::new(notes, &mut shown, &cancel, permissions).run(&Script::parse(&lines(text)));
    (report, shown)
}

fn run(text: &str) -> (Report, Shown) {
    run_on(&mut Notes::default(), text, anywhere())
}

/// The output of a script that must have no errors.
fn output(text: &str) -> String {
    let (_, shown) = run(text);
    assert_eq!(shown.errors, [""; 0], "{text}");
    shown.out
}

#[test]
fn blocks_nest_and_loops_stop_where_they_are_told() {
    let text = "let k = 0\nwhile k < 10\nlet k = k + 1\nif k = 2\ncontinue\nend\nif k > 4\nbreak\n\
                else\necho k $&k\nend\nend\nrepeat 2\necho again\nend\ndowhile 0\necho once\nend\n\
                foreach w a b,c (d)\necho -n $w\nend\necho";
    assert_eq!(output(text), "k 1\nk 3\nk 4\nagain\nagain\nonce\nabcd\n");
}

#[test]
fn break_and_continue_can_leave_several_loops() {
    let text = "foreach a 1 2\nforeach b 1 2\nif $b = 2\ncontinue 2\nend\necho $a$b\nend\n\
                echo never\nend\nforeach a 1 2\nwhile 1\nbreak 2\nend\nend\necho end";
    assert_eq!(output(text), "11\n21\nend\n");
}

#[test]
fn a_misplaced_break_is_an_error_and_the_script_goes_on() {
    let (report, shown) =
        run("break\necho a\nforeach i 1 2\necho $i\nbreak 3\nend\ncontinue\necho b");
    assert_eq!(report.ending, Ending::Finished);
    assert_eq!(shown.out, "a\n1\n2\nb\n");
    assert_eq!(shown.errors.len(), 4, "{:?}", shown.errors);
}

#[test]
fn foreach_keeps_the_parentheses_of_names() {
    let text = "foreach n v(a) v(a,b),v(c)\necho -n <$n\nend\necho\n\
                foreach n ( 1 2 )\necho -n $n\nend\nforeach n (3,4) \"5 6\"\necho -n _$n\nend\necho";
    let text = text.replace('<', "=");
    assert_eq!(output(&text), "=v(a)=v(a,b)=v(c)\n12_3 4_5 6\n");
}

#[test]
fn odd_text_does_not_stop_the_program() {
    let long = "+1".repeat(20_000);
    let (_, shown) = run(&format!(
        "echo $gr\u{f6}\u{df}e\nlet x = 1{long}\nlet y = 1{}\necho on",
        "[0]".repeat(20_000)
    ));
    assert_eq!(shown.errors.len(), 3, "{:?}", shown.errors);
    assert!(shown.out.ends_with("on\n"));
    let nested = format!("define f(x) {}f(x){}\nprint f(1)", "abs(".repeat(50), ")".repeat(50));
    assert_eq!(run(&nested).1.errors.len(), 1);
    // Long sums that people write do work.
    assert_eq!(output(&format!("echo $&(1{})", "+1".repeat(1900))), "1901\n");
}

#[test]
fn variables_and_vectors_replace_their_names() {
    let text = "set name = \"two words\"\nset list = ( a b c )\nset n = 5\nlet v = vector(3)*2\n\
                echo $name $#list $list[2] $list[2-3] $?n $?none {$n}um\necho $&v $&v[1] $&shared";
    assert_eq!(output(text), "two words 3 b b c 1 0 5um\n0 2 4 2 42\n");
}

#[test]
fn a_seed_repeats_the_random_numbers() {
    let text = "setseed 7\nlet a = sgauss(0)\nsetseed 7\nlet b = sgauss(0)\nlet c = sgauss(0)\n\
                if a = b\necho same\nend\nif b <> c\necho different\nend";
    assert_eq!(output(text), "same\ndifferent\n");
}

#[test]
fn defined_functions_take_expressions() {
    let text = "define square(x) x*x\ndefine hyp(a,b) sqrt(square(a)+square(b))\n\
                echo $&hyp(3,4)\nundefine hyp";
    assert_eq!(output(text), "5\n");
    let (_, shown) = run("define again(x) again(x)\nprint again(1)");
    assert!(shown.errors[0].contains("again"), "{:?}", shown.errors);
}

#[test]
fn let_changes_parts_of_a_vector() {
    let text = "let a = vector(5)\nlet a[1] = 10\nlet a[2:3] = vector(2)+7\nprint line a\nlet m = vector(6)\n\
                reshape m [2][3]\nlet m[1][2] = 50\necho $&m[1] $&m[0]";
    let shown = output(text);
    assert_eq!(
        shown,
        "a = (  0.000000e+00\t1.000000e+01\t7.000000e+00\t8.000000e+00\t4.000000e+00\t\n\
         \t)\n3 4 50 0 1 2\n"
    );
    for (wrong, about) in [
        ("let a[1] = 1", "`a`"),
        ("let a = 1\nlet a[3] = 2", "[3,3]"),
        ("let a = 1\nlet a[0] = (1,2)", "complex"),
        ("let a = vector(3)\nlet a[0:1] = 7", "1 values do not fit 2 places"),
    ] {
        let (_, shown) = run(wrong);
        assert!(shown.errors[0].contains(about), "{wrong}: {:?}", shown.errors);
    }
}

#[test]
fn results_become_plots_and_print_shows_the_scale() {
    let mut notes = Notes::default();
    let text = "tran 1 3\nprint v(out)\nprint out[2] @r1[i]\nrun\necho $curplot $plots\n\
                setplot tran1\necho $curplot $&tran2.out[3]";
    let (report, shown) = run_on(&mut notes, text, anywhere());
    assert_eq!(shown.errors, [""; 0]);
    assert!(report.simulated);
    assert_eq!(notes.asked, ["tran 1 3", "run"]);
    let table = "Index   time            v(out)          ";
    assert!(shown.out.contains(table), "{}", shown.out);
    assert!(shown.out.contains("3\t3.000000e+00\t9.000000e+00\t\n"), "{}", shown.out);
    let end = "out[2] = 4.000000e+00\n@r1[i] = 5.000000e+00\ntran2 const tran1 tran2\ntran1 9\n";
    assert!(shown.out.ends_with(end), "{}", shown.out);
}

#[test]
fn a_warning_about_results_appears_once() {
    let mut notes = Notes { trouble: Some("`a` floats".to_owned()), ..Notes::default() };
    let text = "foreach x 1 2 3\ntran 1 3\nend\nprint @r1[i]\nop";
    let (report, shown) = run_on(&mut notes, text, anywhere());
    assert_eq!((report.errors, &shown.warnings[..]), (0, &["`a` floats".to_owned()][..]));
}

#[test]
fn changes_reach_the_simulator() {
    let mut notes = Notes::default();
    let text = "let r = 2k\nalter R1 = r\nalter @r1[tc1] = 0.1\nalter v1 dc = 5\naltermod dm is = 1f\n\
                alterparam x = 3\nalter @v1[pulse] = [ 0 1 2n ]\nreset";
    let (_, shown) = run_on(&mut notes, text, anywhere());
    assert_eq!(shown.errors, [""; 0]);
    let asked = [
        "alter r1 None [2000.0]",
        "alter r1 Some(\"tc1\") [0.1]",
        "alter v1 Some(\"dc\") [5.0]",
        "altermod dm is 0.000000000000001",
        "alterparam x 3",
        "alter v1 Some(\"pulse\") [0.0, 1.0, 2e-9]",
        "reset",
    ];
    assert_eq!(notes.asked, asked);
}

#[test]
fn errors_name_the_line_and_the_script_goes_on() {
    let (report, shown) = run("nosuch\nprint nothing\ntran bad\nshow 1\necho $nope on\n\
                               quit 7\necho never");
    let expected = [
        "s:1: there is no command `nosuch`",
        "s:2: there is no vector `nothing`",
        "s:3: it is bad",
        "s:4: `show` is not supported; `print @r1[p]` shows a quantity of a device",
        "s:5: there is no variable `nope`",
    ];
    assert_eq!(shown.errors, expected);
    assert_eq!((report.ending, report.errors), (Ending::Quit(7), 5));
    assert_eq!(shown.out, "on\n");
}

#[test]
fn a_script_with_broken_blocks_says_where() {
    let (_, shown) = run("if 1\necho no");
    assert!(shown.errors[0].starts_with("s:1: this `if` has no `end`"), "{:?}", shown.errors);
    let (_, shown) = run("end\necho yes");
    assert!(shown.errors[0].starts_with("s:1: `end` belongs to no block"), "{:?}", shown.errors);
    assert_eq!(shown.out, "yes\n");
}

#[test]
fn drawing_commands_point_to_the_viewer() {
    let (report, shown) = run("tran 1 3\nplot v(out)\ngnuplot x v(out)");
    assert_eq!(report.errors, 0);
    assert!(shown.warnings.iter().all(|warning| warning.contains("`ohmic tui`")));
    assert_eq!(shown.warnings.len(), 2);
}

#[test]
fn programs_start_only_with_permission() {
    for command in ["shell echo hi", "!echo hi", "system echo hi"] {
        let (_, shown) = run(command);
        assert!(shown.errors[0].contains("--allow-shell"), "{command}: {:?}", shown.errors);
        assert_eq!(shown.out, "");
    }
    let (_, shown) = run("echo `echo hi`");
    assert!(shown.errors[0].contains("backquotes"), "{:?}", shown.errors);
    let permissions = Permissions { programs: true, ..anywhere() };
    let (_, shown) = run_on(&mut Notes::default(), "shell exit 3", permissions);
    assert_eq!(shown.errors.len(), 1, "{:?}", shown.errors);
}

#[test]
fn files_are_written_but_never_over_the_netlist() {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let deck = folder.join("deck.cir");
    std::fs::write(&deck, "the deck").unwrap();
    let mut notes = Notes { deck: deck.clone(), ..Notes::default() };
    let at = |name: &str| folder.join(name).display().to_string();
    let deck_name = at("deck.cir");
    let text = format!(
        "tran 1 3\necho hi > {deck_name}\nwrite {deck_name}\nwrdata {deck_name} v(out)\n\
         echo first > {out}\necho second >> {out}\nwrdata {data} v(out) v(out)*2\n\
         write {raw} v(out)\nload {raw}\nprint line v(out)",
        out = at("out.txt"),
        data = at("data.txt"),
        raw = at("out.raw"),
    );
    let (_, shown) = run_on(&mut notes, &text, anywhere());
    assert_eq!(shown.errors.len(), 3, "{:?}", shown.errors);
    assert_eq!(std::fs::read_to_string(&deck).unwrap(), "the deck");
    assert_eq!(std::fs::read_to_string(folder.join("out.txt")).unwrap(), "first\nsecond\n");
    let data = std::fs::read_to_string(folder.join("data.txt")).unwrap();
    let last = data.lines().last().unwrap();
    assert_eq!(last, " 3.00000000e+00  9.00000000e+00  3.00000000e+00  1.80000000e+01 ");
    assert!(shown.out.contains("4.000000e+00\t9.000000e+00"), "{}", shown.out);
}

#[test]
fn vectors_of_two_plots_are_written_apart() {
    let folder = std::env::temp_dir().join(format!("ohmic-plots-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let raw = folder.join("two.raw").display().to_string();
    let text = format!(
        "tran 1 2\nsetplot new\nlet s = vector(3)\nlet w = s*2\nwrite {raw} tran1.v(out) w\n\
         destroy all\nload {raw}\necho $plots\nprint line length(w)"
    );
    let shown = output(&text);
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(shown.contains("const tran1 unknown1\n"), "{shown}");
    assert!(shown.contains("length(w) = 3.0"), "{shown}");
}

#[test]
fn the_scale_comes_first_also_beside_shorter_vectors() {
    let raw = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("short.raw").display().to_string();
    let shown = output(&format!(
        "tran 1 3\nlet a = 7\nwrite {raw} v(out) a\nload {raw}\nprint line time[2] v(out)[2] a[2]"
    ));
    assert!(shown.contains("time[2] = 2.0"), "{shown}");
    assert!(shown.contains("a[2] = 7.0"), "{shown}");
}

#[test]
fn an_endless_loop_can_be_interrupted() {
    let (mut notes, mut shown) = (Notes::default(), Shown::default());
    let cancel = CancelToken::default();
    let other = cancel.clone();
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(50));
        other.cancel();
    });
    let script = Script::parse(&lines("while 1\nend"));
    let report = Interpreter::new(&mut notes, &mut shown, &cancel, anywhere()).run(&script);
    stopper.join().unwrap();
    assert_eq!(report.ending, Ending::Interrupted);
}

#[test]
fn compose_spaces_values_like_ngspice() {
    let shown = |command: &str| {
        let (_, shown) = run(&format!("compose x {command}\nset numdgt=5\necho $&x"));
        (shown.out, shown.errors.len())
    };
    for (command, expected) in [
        ("start=-3 stop=4 lin=3", "-3 0.5 4\n"),
        ("start = -3 stop = 4 lin = 3 step = 1", "-3 0.5 4\n"),
        ("start=1 step=2 lin=4", "1 3 5 7\n"),
        ("stop=7 step=2 lin=4", "1 3 5 7\n"),
        ("step=2 lin=3", "0 2 4\n"),
        ("start=0 stop=1 step=0.25", "0 0.25 0.5 0.75 1\n"),
        ("dec=1 start=0.1 stop=100", "0.1 1 10 100\n"),
        ("oct=1 start=1 stop=8", "1 2 4 8\n"),
        ("log=3 start=0.1 stop=10", "0.1 1 10\n"),
        ("center=5 span=2 lin=3", "4 5 6\n"),
    ] {
        assert_eq!(shown(command), (expected.to_owned(), 0), "{command}");
    }
    assert_eq!(shown("start=-1 stop=10 dec=3").1, 2, "no logarithm, so no vector");
    assert_eq!(shown("gauss=5").1, 2);
    let (_, random) =
        run("compose g gauss=20000 mean=3 sd=2\ncompose u unif=20000 mean=3 span=2\n\
         echo $&mean(g) $&stddev(g) $&vecmin(u) $&vecmax(u)");
    let values: Vec<f64> =
        random.out.split_whitespace().map(|value| value.parse().unwrap()).collect();
    for (value, expected) in values.iter().zip([3.0, 2.0, 2.0, 4.0]) {
        assert!((value - expected).abs() < 0.05, "{values:?}");
    }
}

#[test]
fn transpose_swaps_rows_and_columns() {
    let (_, shown) = run("let m = vector(6)\nreshape m [2][3]\ntranspose m\necho $&m\n\
                          echo $&m[2][1]\nlet v = vector(3)\ntranspose v");
    assert_eq!(shown.out, "0 3 1 4 2 5\n5\n");
    assert_eq!(shown.errors.len(), 1, "{:?}", shown.errors);
}

#[test]
fn alter_takes_a_waveform_with_or_without_an_equals_sign() {
    let mut notes = Notes::default();
    let text = "alter @v1[sin] = [ 0 3 1k ]\nalter @V1[sin] [ 0 3 1k ]";
    let (_, shown) = run_on(&mut notes, text, anywhere());
    assert_eq!(shown.errors, [""; 0]);
    assert_eq!(notes.asked, ["alter v1 Some(\"sin\") [0.0, 3.0, 1000.0]"; 2]);
}

#[test]
fn goto_finds_labels_in_open_blocks() {
    // Backwards, forwards, and out of two loops at once.
    let text = "let n = 0\nlabel again\nlet n = n + 1\nif n < 3\ngoto again\nend\necho $&n\n\
                foreach a 1 2\nforeach b 1 2\necho $a$b\nif $b = 2\ngoto out\nend\nend\nend\n\
                echo never\nlabel out\nforeach c 1 2\nif $c = 1\ngoto next\nend\necho $c\n\
                label next\nend\necho end";
    assert_eq!(output(text), "3\n11\n12\n2\nend\n");
}

#[test]
fn goto_without_a_label_goes_on() {
    let (_, shown) = run("if 1\nlabel inside\nend\ngoto inside\ngoto\nlabel\necho on");
    assert_eq!(shown.out, "on\n");
    assert_eq!(shown.errors.len(), 3, "{:?}", shown.errors);
    // The loops that `goto` leaves are really left.
    let (_, shown) = run("while 1\ngoto out\nend\nlabel out\nbreak");
    assert!(shown.errors[0].contains("not in a loop"), "{:?}", shown.errors);
}

#[test]
fn circuits_are_listed_chosen_copied_and_typed() {
    let mut notes = Notes::default();
    let text = "setcirc\nsetcirc 1\nsetcirc 0\nsetcirc two\nsetseed 5\nmc_source\nremcirc\n\
                set r = 2k\ncircbyline A Title\ncircbyline B1 a 0 v={1>0}\ncircbyline R1 a 0 $r\n\
                circbyline .END\ncircbyline left";
    let (_, shown) = run_on(&mut notes, text, anywhere());
    assert_eq!(shown.out, "List of circuits loaded:\n\t1\tNew\nCurrent\t2\tFake\n");
    assert_eq!(shown.errors.len(), 3, "{:?}", shown.errors);
    assert!(shown.errors[2].contains(".end"), "{:?}", shown.errors);
    let netlist = "text \"A Title\\nB1 a 0 v={1>0}\\nR1 a 0 2000\\n.END\\n\"";
    assert_eq!(notes.asked, ["choose 0", "seed 5", "copy", "remove", netlist]);
}

#[test]
fn scripts_can_ask_whether_an_analysis_failed() {
    let (_, shown) = run("op\necho $sim_status\nac bad\necho $sim_status\nop\necho $sim_status");
    assert_eq!(shown.out, "0\n1\n0\n");
}

#[test]
fn only_sensible_seeds_are_taken() {
    let (_, shown) = run("setseed -1\nsetseed 1.5\nsetseed 0");
    assert_eq!(shown.errors.len(), 2, "{:?}", shown.errors);
}

#[test]
fn an_option_without_effect_does_not_stop_a_script() {
    let (_, shown) = run("option noinit\necho on");
    assert_eq!(shown.out, "on\n");
    assert!(shown.errors.is_empty(), "{:?}", shown.errors);
    assert_eq!(shown.warnings, ["it has no effect"]);
}

#[test]
fn a_node_with_any_name_can_get_a_vector() {
    assert!(output("tran 1 3\nlet v(/22) = 7\nprint v(/22)").contains("v(/22) = 7.0"));
    let (_, shown) = run("tran 1 3\nlet a/b = 7");
    assert_eq!(shown.errors.len(), 1);
}

#[test]
fn a_measurement_takes_expressions_of_the_script() {
    let shown = output("tran 1 3\nmeas tran a find v(out) when v(out)=0.5*v(out)+1\nprint a");
    assert!(shown.contains("a = 2.0"), "{shown}");
    let shown = output("tran 1 3\nmeas tran a find v(out) at=vecmax(time)/2");
    assert!(shown.contains("a "), "{shown}");
}

/// `let` changes a vector of the constants if there is one with the name, as in ngspice, and
/// measurements find it there.
#[test]
fn a_measurement_finds_vectors_beside_the_constants() {
    let shown = output(
        "let level = 2\ntran 1 3\nlet c = 2*v(out)\nmeas tran top max c\nlet half = vecmax(c)/2\n\
         meas tran same max v(out)\necho $&top $&same $&half\nmeas tran at when v(out)=level",
    );
    let line = shown.lines().find(|line| line.split(' ').count() == 3).unwrap();
    let values: Vec<f64> = line.split(' ').map(|value| value.parse().unwrap()).collect();
    assert!(values[0] == 2.0 * values[1] && values[1] == values[2], "{shown}");
    assert!(shown.contains("at "), "{shown}");
}

#[test]
fn a_window_beyond_the_results_is_a_warning() {
    let (_, shown) = run("tran 1 3\nmeas tran a max v(out) from=0 to=100");
    assert!(shown.errors.is_empty() && shown.out.contains('='), "{:?}", shown.errors);
    assert!(shown.warnings[0].contains("the window is cut"), "{:?}", shown.warnings);
}

#[test]
fn spectra_are_named_as_in_ngspice() {
    let shown = output(
        "tran 1 3\nset specwindow=none\nfft v(out)\necho $curplot $curplotname\nsetplot tran1\n\
         psd 1 v(out)\necho $curplot $curplotname\nremzerovec\nprint length(frequency)",
    );
    assert!(shown.contains("sp1 Spectrum\n") && shown.contains("sp2 PSD\n"), "{shown}");
    let (_, shown) = run("tran 1 3\npsd v(out)");
    assert!(shown.errors[0].contains("psd width vector"), "{:?}", shown.errors);
}

#[test]
fn a_moving_mean_has_a_window() {
    let shown =
        output("tran 1 3\nset mtimeavgwindow=100\nlet a = mtimeavg(v(out))\nprint a[0] mean(a)");
    let values: Vec<&str> = shown.lines().filter_map(|line| line.split(" = ").nth(1)).collect();
    assert_eq!(values[0], values[1], "{shown}");
}

/// The numbers are those of ngspice 47.
#[test]
fn texts_are_searched_and_cut() {
    let text = "strstr r hello \"\"\necho $r\nstrstr r hello xx\necho $r\nstrstr r hello lo\necho $r\n\
                strslice s hello 3 9\necho $s\nstrslice s hello -4 2\necho $s\n\
                set l = ( a b c d )\nshift l\necho $l\nshift l 2\necho $l\nset argv = ( x y )\n\
                shift\necho $argv\nstrcmp f a b\necho $f";
    assert_eq!(output(text), "5\n-1\n3\nlo\nel\nb c d\nd\ny\n-1\n");
    for wrong in ["strstr r", "strslice s ab 3 1", "strslice s ab -3 1", "shift nothing"] {
        assert_eq!(run(wrong).1.errors.len(), 1, "{wrong}");
    }
}

#[test]
fn aliases_stand_for_commands() {
    let text = "alias say echo so\nsay A B\nalias say\nalias both alterparam P =\nboth 3";
    let mut notes = Notes::default();
    let (_, shown) = run_on(&mut notes, text, anywhere());
    assert_eq!((shown.out.as_str(), shown.errors.len()), ("so a b\nsay\techo so\n", 0));
    assert_eq!(notes.asked, ["alterparam p 3"]);
    let (_, shown) = run("alias say echo so\nunalias say other\nsay a\nalias echo echo x\necho y");
    assert_eq!((shown.out.as_str(), shown.errors.len()), ("x y\n", 1));
}

/// ngspice 47 prints the same line and has an error for the loop.
#[test]
fn aliases_may_stand_for_aliases() {
    let text = "alias p q 1\nalias q r 2\nalias r echo r\np 3\nalias x y\nalias y x\nx\necho on";
    let (_, shown) = run(text);
    assert_eq!(shown.out, "r 2 1 3\non\n");
    assert_eq!(shown.errors.len(), 1);
    assert!(shown.errors[0].contains("leads back to itself"), "{:?}", shown.errors);
    let (_, shown) = run("alias p echo p\nunalias *\np\nalias");
    assert_eq!((shown.out.as_str(), shown.errors.len()), ("", 1));
}

#[test]
fn the_old_style_changes_several_parameters() {
    let mut notes = Notes::default();
    let text = "alter q1 area 2 temp 30\naltermod qm bf 200 is 1f\naltermod qm file = more.txt";
    let (_, shown) = run_on(&mut notes, text, anywhere());
    let expected = [
        "alter q1 Some(\"area\") [2.0]",
        "alter q1 Some(\"temp\") [30.0]",
        "altermod qm bf 200",
        "altermod qm is 0.000000000000001",
    ];
    assert_eq!(notes.asked, expected);
    assert!(shown.errors[0].contains("`altermod ... file=` is not supported"));
}

#[test]
fn plots_are_compared_and_emptied() {
    let text = "tran 1\ntran 1\ndiff tran1 tran2\nlet out[2] = 5\nlet more = 1\ndiff tran1 tran2\n\
                diff tran1 tran2 time\nunlet all\ndisplay";
    let out = output(text);
    assert!(out.starts_with(
        "more of tran2 is not in tran1\ntran1.out[2] = 4.000000e+00    tran2.out[2] = 5.000000e+00\n"
    ));
    assert!(out.contains("time ") && !out.contains("    out "), "{out}");
}

#[test]
fn linearize_takes_a_number_of_points() {
    let text = "tran 1\nlinearize np=4\necho $&length(time) $&time[3]\nsetplot tran1\n\
                linearize np=auto2n out\necho $&length(time) $&time[7] $&out[7]";
    let (_, shown) = run(text);
    assert_eq!(shown.out, "4 1.5\n8 3.5 9\n");
    assert!(shown.warnings[0].contains("after the end of the results"), "{:?}", shown.warnings);
}

#[test]
fn the_number_of_points_may_follow_the_vectors() {
    let text = "tran 1\nlinearize out np=4\necho $&length(time)\nsetplot tran1\n\
                linearize out np = auto2n\necho $&length(time) $&out[7]";
    let (_, shown) = run(text);
    assert_eq!((shown.out.as_str(), shown.errors.len()), ("4\n8 9\n", 0));
}

#[test]
fn variables_change_how_results_are_shown() {
    let listed = output("tran 1\nset nosort\ndisplay");
    assert!(listed.find("time ") < listed.find("out "), "{listed}");
    let listed = output("tran 1\ndisplay");
    assert!(listed.find("time ") > listed.find("out "), "{listed}");
    let measured = output("tran 1\nset measureprec=2\nmeas tran top max v(out)");
    assert_eq!(measured.trim_end(), "top                 =  9.00e+00");
    assert_eq!(output("set x=1\nunset *\necho $?x"), "0\n");
    let (_, shown) = run("set xtrtol=7\nset mine=7");
    assert_eq!(shown.warnings, ["`set xtrtol` has no effect"]);
}

#[test]
fn noclobber_protects_files() {
    let folder = std::env::temp_dir().join(format!("ohmic-noclobber-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("a.txt");
    let name = file.display();
    let text = format!("echo a > {name}\nset noclobber\necho b > {name}\necho c >> {name}");
    let (_, shown) = run(&text);
    let kept = std::fs::read_to_string(&file).unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!((kept.as_str(), shown.errors.len()), ("a\n", 2));
}
