//! Lines of HSPICE from tables over the frequency. The tables are samples of the
//! analytic law of `RLGCMODEL`, which other tests compare with exact solutions, so
//! that both must do the same.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::f64::consts::{PI, TAU};
use std::fmt::Write as _;
use std::path::PathBuf;

use ohmic_base::CancelToken;
use ohmic_circuit::{LoadContext, LoadLimits};
use ohmic_results::Table;
use ohmic_session::{BatchSettings, Session};

type Triangle = &'static [f64];

/// `r`, `l`, `g`, `c`, `rs` and `gd` per metre, as lower triangles.
struct Law {
    size: usize,
    cells: [Triangle; 6],
}

const ONE: Law =
    Law { size: 1, cells: [&[5.0], &[333e-9], &[1e-4], &[133e-12], &[1e-3], &[16.7e-12]] };
/// Three different wires whose losses mix the modes.
const THREE: Law = Law {
    size: 3,
    cells: [
        &[4.2, 0.2, 6.2, 0.2, 0.2, 5.6],
        &[300e-9, 80e-9, 280e-9, 30e-9, 90e-9, 350e-9],
        &[1e-4, 0.0, 2e-4, 0.0, 0.0, 1e-4],
        &[110e-12, -20e-12, 130e-12, -3e-12, -25e-12, 95e-12],
        &[1e-3, 0.2e-3, 1.3e-3, 0.1e-3, 0.2e-3, 0.9e-3],
        &[14e-12, -2.5e-12, 16e-12, -0.4e-12, -3e-12, 12e-12],
    ],
};

/// The conductance and the capacitance of a dielectric with a `gd` of 1, up to 10 THz.
fn dielectric(frequency: f64) -> [f64; 2] {
    let x = frequency / 1e13;
    [frequency, 1e13 / (PI * PI * frequency) * x * (1.0 / x).asinh()].map(|y| y / x.hypot(1.0))
}

fn numbers(cells: impl IntoIterator<Item = f64>) -> String {
    cells.into_iter().fold(String::new(), |mut text, cell| {
        write!(text, " {cell:.12e}").unwrap();
        text
    })
}

impl Law {
    fn analytic(&self) -> String {
        let mut text = format!(".model mm W MODELTYPE=RLGC N={}\n", self.size);
        for (name, cells) in ["Ro", "Lo", "Go", "Co", "Rs", "Gd"].iter().zip(self.cells) {
            writeln!(text, "+ {name}={}", numbers(cells.iter().copied())).unwrap();
        }
        text
    }

    /// `r`, `l`, `g` and `c` at a frequency.
    fn at(&self, frequency: f64) -> [Vec<f64>; 4] {
        let [r, l, g, c, rs, gd] = self.cells;
        let sum = |first: Triangle, factor: f64, second: Triangle| -> Vec<f64> {
            first.iter().zip(second).map(|(a, b)| a + factor * b).collect()
        };
        if frequency == 0.0 {
            return [r, l, g, c].map(<[f64]>::to_vec);
        }
        let [conductance, capacitance] = dielectric(frequency);
        let nominal = dielectric(1e9)[1];
        [
            sum(r, frequency.sqrt(), rs),
            sum(l, 1.0 / (TAU * frequency.sqrt()), rs),
            sum(g, conductance, gd),
            sum(c, capacitance - nominal, gd),
        ]
    }

    /// Tables with these frequencies above zero.
    fn tables(&self, frequencies: &[f64]) -> String {
        let mut text = format!(
            ".model mm W MODELTYPE=TABLE N={} LMODEL=lm CMODEL=cm RMODEL=rm GMODEL=gm\n",
            self.size
        );
        for (index, name) in ["rm", "lm", "gm", "cm"].into_iter().enumerate() {
            write!(
                text,
                ".model {name} SP N={} SPACING=NONUNIFORM VALTYPE=REAL\n+ DATA=({},\n",
                self.size,
                frequencies.len() + 1
            )
            .unwrap();
            for &frequency in std::iter::once(&0.0).chain(frequencies) {
                let cells = numbers(self.at(frequency)[index].iter().copied());
                writeln!(text, "+ ({frequency:.12e}{cells})").unwrap();
            }
            text.push_str("+ )\n");
        }
        text
    }
}

/// `count` frequencies from 100 kHz, `per_decade` in each decade.
fn decades(count: i32, per_decade: i32) -> Vec<f64> {
    (0..count).map(|k| 1e5 * 10.0_f64.powf(f64::from(k) / f64::from(per_decade))).collect()
}

fn load(text: &str, context: LoadContext) -> Result<(Session, Vec<String>), Vec<String>> {
    let text = format!("lines\n.options dialect=hspice\n{text}\n.end\n");
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests");
    let (session, loaded) = Session::parse_in(folder.join("deck.cir"), text, &[], context);
    let messages: Vec<_> = loaded.diagnostics.iter().map(|found| found.message.clone()).collect();
    session.map(|session| (session, messages.clone())).ok_or(messages)
}

fn run(text: &str) -> (Table, Vec<String>) {
    let (session, messages) =
        load(text, LoadContext::default()).unwrap_or_else(|found| panic!("{found:?}"));
    let cancel = CancelToken::default();
    let mut points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    let mut outcome = points.remove(0).analyses.remove(0);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    (outcome.tables.remove(0), messages)
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let found = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[found.unwrap_or_else(|| panic!("no `{name}`: {:?}", table.info.variables))]
}

/// A line of `size` conductors that is badly matched at both ends.
fn deck(size: usize, model: &str, analysis: &str) -> String {
    let source = if model.contains("=TABLE") { "TABLEMODEL" } else { "RLGCMODEL" };
    let ends = |end: char| (1..=size).fold(String::new(), |text, k| format!("{text} {end}{k}"));
    let mut text = format!(
        "V1 in 0 ac 1 pwl(0 0 1n 0 1.05n 1)\nR1 in a1 30\nR2 b1 0 200\nC1 b1 0 1p\n\
         W1{} 0{} 0 {source}=mm N={size} L=0.3\n{model}",
        ends('a'),
        ends('b')
    );
    for k in 2..=size {
        write!(text, "Ra{k} a{k} 0 40\nRb{k} b{k} 0 70\n").unwrap();
    }
    text + analysis
}

/// Values of a waveform between its points.
fn value(times: &[f64], values: &[f64], time: f64) -> f64 {
    let next = times.partition_point(|&t| t < time).clamp(1, times.len() - 1);
    let share = (time - times[next - 1]) / (times[next] - times[next - 1]);
    values[next - 1] + share * (values[next] - values[next - 1])
}

/// The largest difference of two transient analyses in these signals.
fn distance([a, b]: [&Table; 2], names: &[&str]) -> f64 {
    let of_signal = |name: &&str| {
        let [a, b] = [a, b].map(|table| (column(table, "time"), column(table, name)));
        let last = a.0[a.0.len() - 1];
        let times = (0..=4000).map(|k| f64::from(k) / 4000.0 * last);
        let error = |time| (value(a.0, a.1, time) - value(b.0, b.1, time)).abs();
        times.map(error).fold(0.0, f64::max)
    };
    names.iter().map(of_signal).fold(0.0, f64::max)
}

/// At the frequencies of the tables small signals and noise are those of the law.
#[test]
fn small_signals_have_the_values_of_the_table() {
    let frequencies = decades(26, 5);
    for law in [ONE, THREE] {
        let far = format!("v(b{})", law.size);
        for (analysis, names) in [
            (".ac dec 5 1e5 1e10".to_owned(), ["v(a1)", "v(b1)", &far]),
            (".noise v(b1) V1 dec 5 1e5 1e10".to_owned(), ["onoise_spectrum"; 3]),
        ] {
            let [table, exact] = [law.tables(&frequencies), law.analytic()]
                .map(|model| run(&deck(law.size, &model, &analysis)).0);
            for name in names {
                let pairs = column(&table, name).iter().zip(column(&exact, name));
                for (found, expected) in pairs {
                    let near = (found - expected).abs() < 1e-8 * expected.abs().max(1e-3);
                    let near =
                        near || analysis.contains("noise") && (found / expected - 1.0).abs() < 1e-8;
                    assert!(near, "{name}: {found:e} {expected:e} in {analysis}");
                }
            }
        }
    }
}

/// Over time the closest causal line replaces the tables. It must be the line that
/// they were taken from.
#[test]
fn waveforms_are_those_of_the_law() {
    let of_three = &["v(a1)", "v(b1)", "v(b2)", "v(a3)"][..];
    let of_one = &of_three[..2];
    for (law, names, reltol, stop, largest) in [
        (ONE, of_one, "1e-3", "12n", 6e-4),
        (ONE, of_one, "1e-5", "12n", 6e-5),
        (THREE, of_three, "1e-3", "6n", 6e-4),
    ] {
        let analysis = format!(".options reltol={reltol}\n.tran 10p {stop}");
        let models = [law.tables(&decades(57, 10)), law.analytic()];
        let [(table, notes), (exact, _)] =
            models.map(|model| run(&deck(law.size, &model, &analysis)));
        assert!(notes.is_empty(), "{notes:?}");
        let error = distance([&table, &exact], names);
        assert!(error < largest, "{error:e} with {reltol}");
    }
}

/// `.hb` finds at a frequency of the table what `.ac` does, and the operating point
/// has the resistance of the first row.
#[test]
fn a_periodic_state_and_the_state_at_rest_follow_the_table() {
    let model = ONE.tables(&decades(57, 10));
    let line =
        "V1 in 0 0 sin(0 1 1g)\nR1 in a 30\nR2 b 0 200\nW1 a 0 b 0 TABLEMODEL=mm N=1 L=0.3\n";
    let (periodic, _) = run(&format!("{line}{model}.hb 1g 3"));
    let found = column(&periodic, "v(b)");
    let line = line.replace("0 sin(0 1 1g)", "0 ac 1");
    let (small, _) = run(&format!("{line}{model}.ac lin 1 1g 1g"));
    let small = column(&small, "v(b)");
    let largest = found.iter().fold(0.0_f64, |most, value| most.max(value.abs()));
    let expected = small.iter().fold(0.0_f64, |sum, value| sum.hypot(*value));
    assert!((largest / expected - 1.0).abs() < 1e-2, "{found:?} {expected}");
    let line = line.replace("0 ac 1", "1").replace("200", "1");
    let (rest, _) = run(&format!("{line}{}.op", model.replace("GMODEL=gm", "")));
    let expected = 1.0 / (30.0 + 1.0 + 1.5);
    assert!((column(&rest, "v(b)")[0] / expected - 1.0).abs() < 1e-9);
}

/// Between two rows lies a straight line, and beyond them what the table says.
#[test]
fn values_between_and_beyond_the_rows() {
    let table = |rest: &str| {
        format!(
            ".model mm W MODELTYPE=TABLE N=1 LMODEL=lm CMODEL=cm RMODEL=rm\n\
             .model lm SP N=1 VALTYPE=REAL DATA=(1 300n)\n\
             .model cm SP N=1 VALTYPE=REAL DATA=(1 120p)\n\
             .model rm SP N=1 VALTYPE=REAL SPACING=POI {rest} DATA=(3 0 10 1g 20 2g 40)\n"
        )
    };
    let constant = |r: f64| format!(".model mm W MODELTYPE=RLGC N=1 Lo=300n Co=120p Ro={r}\n");
    for (rest, frequency, resistance) in [
        ("", "0.25g", 12.5),
        ("", "1.5g", 30.0),
        ("", "2g", 40.0),
        ("", "5g", 40.0),
        ("EXTRAPOLATION=STEP", "5g", 40.0),
        ("EXTRAPOLATION=LINEAR", "3g", 60.0),
        ("INFINITY=90 EXTRAPOLATION=LINEAR", "3g", 90.0),
    ] {
        let analysis = format!(".ac lin 1 {frequency} {frequency}");
        let [found, expected] = [table(rest), constant(resistance)]
            .map(|model| column(&run(&deck(1, &model, &analysis)).0, "v(b1)").to_vec());
        for (found, expected) in found.iter().zip(&expected) {
            assert!((found - expected).abs() < 1e-10, "{rest} at {frequency}: {found} {expected}");
        }
    }
}

/// All ways to write one table give the same line.
#[test]
fn tables_can_be_written_in_many_ways() {
    let with = |rest: &str| {
        let model = format!(
            ".model mm W MODELTYPE=TABLE N=2 LMODEL=lm CMODEL=cm RMODEL=rm\n\
             .model lm SP N=2 VALTYPE=REAL DATA=(1 300n 60n 280n)\n\
             .model cm SP N=2 VALTYPE=REAL DATA=(1 (120p -10p 110p))\n.model rm SP {rest}\n"
        );
        column(&run(&deck(2, &model, ".ac lin 1 3meg 3meg")).0, "v(b2)").to_vec()
    };
    let expected =
        with("N=2 VALTYPE=REAL SPACING=POI DATA=(3 (0 5 1 6) (1meg 7 1 8) (10meg 9 1 9))");
    for rest in [
        "N=2 VALTYPE=REAL SPACING=NONUNIFORM DATA=(3, 0,5,1,6, 1meg,7,1,8, 10meg,9,1,9)",
        "N=2 VALTYPE=REAL SPACING=POI DC=5 1 6 DATA=(2 (1meg 7 1 8) (10meg 9 1 9))",
        "N=2 VALTYPE=REAL SPACING=POI DATAFILE=files/table.dat",
        "N=2 VALTYPE=REAL SPACING=POI MATRIX=NONSYMMETRIC \
         DATA=(3 (0 5 1 1 6) (1meg 7 1 1 8) (10meg 9 1 1 9))",
        "N=2 VALTYPE=REAL SPACING=LOG FSTART=1meg FSTOP=10meg DC=(5 1 6) DATA=(2 7 1 8 9 1 9)",
        "N=2 VALTYPE=REAL SPACING=DEC NI=1 FSTART=1meg DC=(5 1 6) DATA=(2 7 1 8 9 1 9)",
        "N=2 VALTYPE=REAL SPACING=LIN FSTART=1meg DF=9meg DC=(5 1 6) DATA=(2 7 1 8 9 1 9)",
        "N=2 VALTYPE=REAL FSTART=1meg FSTOP=10meg DC=(5 1 6) DATA=(2 7 1 8 9 1 9)",
    ] {
        for (found, expected) in with(rest).iter().zip(&expected) {
            assert!((found - expected).abs() < 1e-12, "{rest}: {found} {expected}");
        }
    }
}

/// The least energy that the line has taken up at any time, in the units of
/// `v * i * t`.
fn least_energy(table: &Table) -> f64 {
    let [time, v1, v2] = ["time", "v(a1)", "v(b1)"].map(|name| column(table, name));
    let [i1, i2] = ["i(w1#i1_1)", "i(w1#i2_1)"].map(|name| column(table, name));
    let power = |k: usize| v1[k] * i1[k] + v2[k] * i2[k];
    let mut energy = 0.0;
    (1..time.len()).fold(0.0, |least: f64, k| {
        energy += (time[k] - time[k - 1]) * f64::midpoint(power(k - 1), power(k));
        least.min(energy)
    })
}

/// Tables that no line has give a warning with the frequency, and over time a line
/// that never gives more energy than it got.
#[test]
fn impossible_tables_give_a_warning_and_no_energy() {
    let rows = |values: &str| {
        format!(
            ".model mm W MODELTYPE=TABLE N=1 LMODEL=lm CMODEL=cm RMODEL=rm\n\
             .model cm SP N=1 VALTYPE=REAL DATA=(1 120p)\n{values}"
        )
    };
    let not_causal = rows(
        ".model lm SP N=1 VALTYPE=REAL DATA=(1 300n)\n\
         .model rm SP N=1 VALTYPE=REAL SPACING=POI DATA=(5 0 5 1meg 5 100meg 300 1g 1000 10g 3000)\n",
    );
    let active = rows(
        ".model lm SP N=1 VALTYPE=REAL DATA=(1 300n)\n\
         .model rm SP N=1 VALTYPE=REAL SPACING=POI DATA=(4 0 5 1meg 5 100meg -20 1g 5)\n",
    );
    let rising = rows(
        ".model lm SP N=1 VALTYPE=REAL SPACING=POI DATA=(4 0 100n 1meg 100n 100meg 300n 1g 900n)\n\
         .model rm SP N=1 VALTYPE=REAL DATA=(1 5)\n",
    );
    for (model, expected) in [
        (
            not_causal,
            &["no causal line has these tables", "impedance of `r` and `l` differs", "Hz"][..],
        ),
        (active, &["resistance is not that of a passive line at 1.0000e8 Hz"]),
        (rising, &["no causal line has these tables", "e9 Hz"]),
    ] {
        let (table, notes) = run(&deck(1, &model, ".tran 10p 30n"));
        for expected in expected {
            assert!(notes.iter().any(|note| note.contains(expected)), "{expected}: {notes:?}");
        }
        let last = column(&table, "v(b1)").last().unwrap();
        assert!((0.5..1.0).contains(last), "{last}");
        // It took up some 1e-11.
        assert!(least_energy(&table) > -1e-16, "{:e}", least_energy(&table));
    }
}

/// A long line whose tables end early has relaxations that are much stronger than
/// one neper beyond the tables.
#[test]
fn strong_relaxations_have_an_answer() {
    let frequencies: Vec<f64> = (1..=200).map(|k| f64::from(k) * 1e8).collect();
    let analysis = ".tran 10p 12n";
    let [(table, notes), (exact, _)] =
        [ONE.tables(&frequencies), ONE.analytic()].map(|model| run(&deck(1, &model, analysis)));
    // Between zero and 100 MHz the table has a straight line in place of a root.
    assert!(notes.iter().any(|note| note.contains("More frequencies")), "{notes:?}");
    let error = distance([&table, &exact], &["v(a1)", "v(b1)"]);
    assert!(error < 1e-3, "{error:e}");
}

#[test]
fn mistakes_are_named() {
    let line = "R1 a 0 1\nR2 b 0 1\nW1 a 0 b 0 TABLEMODEL=mm N=1 L=1\n";
    let with = |r: &str| {
        format!(
            "{line}.model mm W MODELTYPE=TABLE N=1 LMODEL=lm CMODEL=lm RMODEL=rm\n\
             .model lm SP N=1 VALTYPE=REAL DATA=(1 1n)\n.model rm SP {r}"
        )
    };
    for (text, message) in [
        (with("N=1 DATA=(1 1)"), "needs `valtype=real`"),
        (with("N=2 VALTYPE=REAL DATA=(1 1 2 3)"), "conductors is 2"),
        (with("VALTYPE=REAL DATA=(2 1)"), "announces 2 points with 1 numbers each, but has 1"),
        (with("VALTYPE=REAL DATA=(2 1 2)"), "`fstop` is missing"),
        (with("VALTYPE=REAL SPACING=DEC DATA=(2 1 2)"), "`fstart` above zero"),
        (with("VALTYPE=REAL SPACING=POI DATA=(2 1 2 1 3)"), "the frequencies must rise"),
        (with("VALTYPE=REAL SPACING=BARK DATA=(1 2)"), "`spacing` is `bark`"),
        (with("VALTYPE=REAL DATA=(1 2) INFINITY=(1 2)"), "`infinity` has 2 numbers, but needs 1"),
        (with("VALTYPE=REAL"), "either `data` or `datafile`"),
        (with("VALTYPE=REAL DATA=(1 2) COLOR=3"), "no parameter `color`"),
        (with("VALTYPE=REAL DATAFILE=files/none.dat"), "cannot read `files/none.dat`"),
        (with("VALTYPE=REAL DATA=(1 -2)"), "`r` must not have a negative eigenvalue"),
        (with("VALTYPE=REAL DATA=(1 1)").replace("(1 1n)", "(1 -1n)"), "must be positive definite"),
        (format!("{line}.model mm W MODELTYPE=TABLE N=1"), "needs `lmodel` and `cmodel`"),
        (format!("{line}.model mm W MODELTYPE=TABLE LMODEL=x CMODEL=x"), "`x` is not defined"),
        (format!("{line}.model mm W MODELTYPE=RLGC Lo=1n Co=1n"), "needs `modeltype=table`"),
        (line.replace("TABLEMODEL", "FSMODEL"), "`fsmodel` of a line is not supported"),
    ] {
        let found = load(&text, LoadContext::default()).map(|_| ()).unwrap_err();
        assert!(found.iter().any(|found| found.contains(message)), "{text}: {found:?}");
    }
    let odd = "VALTYPE=REAL DATA=(1 1) INTERPOLATION=SPLINE EXTRAPOLATION=NONE";
    let text = with(odd).replace("L=1\n", "L=1 FGD=1g\n").replace("=TABLE", "=TABLE FITGC=1");
    let (_, notes) = load(&text, LoadContext::default()).unwrap();
    for name in ["interpolation=spline", "extrapolation=none", "fgd", "fitgc"] {
        assert!(notes.iter().any(|note| note.contains(name)), "{name}: {notes:?}");
    }
    for (rest, unused) in [
        ("DATA=(1 5) DC=7", &["dc"][..]),
        ("SPACING=POI FSTART=1 FSTOP=2 DF=3 NI=4 DATA=(1 0 5)", &["fstart", "fstop", "df", "ni"]),
        ("FSTART=0 FSTOP=9 DF=3 DATA=(2 5 5)", &["fstop"]),
        ("SPACING=DEC NI=1 FSTART=1k FSTOP=9 DATA=(2 5 5) DC=5", &["fstop"]),
        ("SPACING=LOG FSTART=1k FSTOP=1meg NI=3 DATA=(2 5 5) DC=5", &["ni"]),
    ] {
        let text = with(&format!("VALTYPE=REAL {rest}"));
        let (_, mut notes) = load(&text, LoadContext::default()).unwrap();
        notes.retain(|note| note.contains("has no effect on its frequencies"));
        let named =
            notes.iter().zip(unused).all(|(note, name)| note.contains(&format!("`{name}`")));
        assert!(named && notes.len() == unused.len(), "{rest}: {notes:?}");
    }
}

/// Every element that uses a table of a server's guest counts, but lines that share a
/// model share its tables.
#[test]
fn tables_have_a_limit() {
    let text = deck(1, &ONE.tables(&decades(57, 10)), ".op");
    let limits = LoadLimits { table_values: 300, ..LoadLimits::default() };
    let context = LoadContext { limits, ..LoadContext::default() };
    let found = load(&text, context).map(|_| ()).unwrap_err();
    assert!(found.iter().any(|found| found.contains("more than 300 numbers")), "{found:?}");
}
