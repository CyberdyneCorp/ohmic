//! Small models with values that were worked out by hand.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test may stop at the first mistake")]

use std::sync::Arc;

use ohmic_veriloga::form::{BranchId, Module, NodeId, ParameterId, PrintKind, Type, VariableId};
use ohmic_veriloga::reference::{Device, Dual, Outcome, Point, Unknown, VOLT_PER_KELVIN, Value};
use ohmic_veriloga::{Library, NoFiles, Options, compile};

fn library(text: &str) -> Library {
    let text = format!("`include \"disciplines.vams\"\n`include \"constants.vams\"\n{text}");
    compile("test.va", &text, &NoFiles, &Options::default()).unwrap_or_else(|why| panic!("{why}"))
}

/// A module `m` with terminals `a` and `c` around `body`.
fn model(body: &str) -> Library {
    library(&format!("module m(a, c); inout a, c; electrical a, c;\n{body}\nendmodule"))
}

fn near(value: f64, expected: f64) {
    let error = (value - expected).abs();
    assert!(error <= 1e-12 * expected.abs().max(1e-30), "{value} is not {expected}");
}

/// The state with these node potentials.
fn point(device: &Device<'_>, potentials: &[f64]) -> Point {
    let mut point = device.point();
    point.values[..potentials.len()].copy_from_slice(potentials);
    point
}

/// Runs a module with parameters and node potentials.
fn run(module: &Module, given: &[(&str, Value)], potentials: &[f64]) -> Outcome {
    let device = Device::new(module, given).unwrap();
    device.evaluate(&point(&device, potentials)).unwrap()
}

/// The value of a variable of a model at the end of an evaluation.
fn variable(module: &Module, outcome: &Outcome, name: &str) -> Value {
    let index = module.variables.iter().position(|variable| variable.name == name).unwrap();
    outcome.variables[index][0].clone()
}

/// What `x` is after the statements in `body`.
fn result_of(declarations: &str, body: &str) -> Value {
    let library = model(&format!("{declarations}\nanalog begin {body} end"));
    let module = &library.modules[0];
    variable(module, &run(module, &[], &[]), "x")
}

#[test]
fn a_diode_has_its_current_conductance_charge_and_noise() {
    let library = model(
        "parameter real is = 1e-14 from (0:inf);
         parameter real n = 1 from [1:10];
         parameter real tau = 1n;
         real vd, id;
         analog begin
            vd = V(a, c) / (n * $vt);
            id = is * (exp(vd) - 1);
            I(a, c) <+ id + ddt(tau * id);
            I(a, c) <+ white_noise(2 * `P_Q * id, \"shot\");
         end",
    );
    let module = &library.modules[0];
    let outcome = run(module, &[("n", Value::Integer(2))], &[0.7, 0.1]);
    let vt = 2.0 * 300.15 * VOLT_PER_KELVIN;
    let id = 1e-14 * ((0.6 / vt).exp() - 1.0);
    let gd = 1e-14 * (0.6 / vt).exp() / vt;

    let drive = outcome.drive(BranchId::new(0)).unwrap();
    assert!(!drive.is_potential);
    near(drive.value.still.value, id);
    near(drive.value.still.slope(0), gd);
    near(drive.value.still.slope(1), -gd);
    let charge = drive.value.charge.as_ref().unwrap();
    near(charge.value, 1e-9 * id);
    near(charge.slope(0), 1e-9 * gd);
    assert_eq!(drive.value.noise.len(), 1);
    near(outcome.noise[0].values[0], 2.0 * 1.602_176_462e-19 * id);
    assert_eq!(module.noise[0].name.as_deref(), Some("shot"));
}

#[test]
fn whole_and_real_numbers_follow_the_standard() {
    let cases = [
        ("7 / 2", 3.0),
        ("7 / 2.0", 3.5),
        ("-7 / 2", -3.0),
        ("-10 % 3", -1.0),
        ("10 % 3.75", 2.5),
        ("2 ** 3 ** 2", 64.0),
        ("-2 ** 2", 4.0),
        ("1 - 2 - 3", -4.0),
        ("1 + 2 << 1", 6.0),
        ("5 & 3 | 8 ^ 1", 9.0),
        ("~5", -6.0),
        ("!0 + !3", 1.0),
        ("0.4 ? 1 : 2", 1.0),
        ("1 ? 2 : 3 ? 4 : 5", 2.0),
        ("3 > 2 == 1", 1.0),
        ("max(1, 2.5) + min(3, 4)", 5.5),
        ("abs(-3) / 2", 1.0),
        ("pow(2, -1)", 0.5),
        ("2 ** -1", 0.5),
        ("ln(exp(2)) + log(100)", 4.0),
        ("floor(-1.5) + ceil(1.2)", 0.0),
        ("hypot(3, 4) + $sqrt(16)", 9.0),
        ("(1 || 1 / 0) + (0 && 1 / 0)", 1.0),
    ];
    for (text, value) in cases {
        let Value::Real(found) = result_of("real x;", &format!("x = {text};")) else {
            panic!("{text}")
        };
        assert!((found - value).abs() < 1e-14, "{text} = {found}");
    }
    let rounded = result_of("integer x;", "x = -1.5;");
    assert_eq!(rounded, Value::Integer(-2));
}

#[test]
fn loops_cases_and_arrays_work() {
    let sum = "x = 0; for (i = 1; i <= 4; i = i + 1) x = x + i;
               while (x < 20) x = x * 2; repeat (3) x = x + 1;";
    assert_eq!(result_of("integer x, i;", sum), Value::Integer(23));

    let case = "case (k) 1, 2: x = 10; default: x = 20; 3.5: x = 30; endcase";
    assert_eq!(result_of("integer x; real k = 2;", case), Value::Integer(10));
    assert_eq!(result_of("integer x; real k = 3.5;", case), Value::Integer(30));
    assert_eq!(result_of("integer x; real k = 4;", case), Value::Integer(20));

    let array = "y[2] = p[1] + 10 * p[3]; x = y[2] + y[-1];";
    let declarations = "real x; real y[-1:2] = '{5, 6, 7, 8};
                        localparam integer top = 1 + 2;
                        parameter real p[top:1] = '{0.3, 0.2, 0.1};";
    assert_eq!(result_of(declarations, array), Value::Real(0.1 + 3.0 + 5.0));
}

#[test]
fn functions_have_inputs_outputs_and_their_own_variables() {
    let library = model(
        "parameter real gain = 2;
         analog function real split;
            input v; output whole; inout count;
            real v; integer whole, count; real unset;
            begin
                whole = floor(v);
                count = count + 1;
                split = gain * (v - whole) + unset;
                unset = 100;
            end
         endfunction
         real x; integer w, n;
         analog begin
            n = 5;
            x = split(3.25, w, n);
            x = x + split(1.5, w, n);
            begin : inner
                real x;
                x = 77;
            end
         end",
    );
    let module = &library.modules[0];
    let outcome = run(module, &[], &[]);
    assert_eq!(variable(module, &outcome, "x"), Value::Real(1.5));
    assert_eq!(variable(module, &outcome, "w"), Value::Integer(1));
    assert_eq!(variable(module, &outcome, "n"), Value::Integer(7));
    assert_eq!(variable(module, &outcome, "inner.x"), Value::Real(77.0));
}

#[test]
fn both_directions_of_an_unnamed_branch_are_one() {
    let library = model("analog begin I(a, c) <+ 1; I(c, a) <+ 0.25; end");
    let outcome = run(&library.modules[0], &[], &[]);
    assert_eq!(outcome.drives.len(), 1);
    near(outcome.drives[0].value.still.value, 0.75);
}

#[test]
fn the_last_kind_of_contribution_wins() {
    let library = model(
        "parameter integer r = 0;
         electrical i; branch (a, i) b;
         analog begin
            I(b) <+ 3;
            if (r) I(b) <+ V(b) / r; else V(b) <+ 0;
            I(i, c) <+ I(b);
         end",
    );
    let module = &library.modules[0];
    let short = run(module, &[], &[]);
    let drive = short.drive(BranchId::new(0)).unwrap();
    assert!(drive.is_potential && drive.value.still == Dual::default());

    let ohmic = run(module, &[("r", Value::Integer(2))], &[1.0, 0.0, 0.5]);
    let drive = ohmic.drive(BranchId::new(0)).unwrap();
    assert!(!drive.is_potential);
    near(drive.value.still.value, 3.25);

    // The flow of the first branch is an unknown of its own.
    let device = Device::new(module, &[]).unwrap();
    let mut state = device.point();
    let flow = device.unknown(Unknown::Flow(BranchId::new(0)));
    state.values[flow] = 0.125;
    let outcome = device.evaluate(&state).unwrap();
    let drive = outcome.drive(BranchId::new(1)).unwrap();
    assert_eq!((drive.value.still.value, drive.value.still.slope(flow)), (0.125, 1.0));
    let uses = module.branches[0].uses;
    assert!(uses.drives_flow && uses.drives_potential && uses.reads_flow && uses.reads_potential);
}

#[test]
fn noise_does_not_open_a_shorted_branch() {
    let cases = [
        ("V(a, c) <+ 0; I(c, a) <+ -2 * white_noise(1) / 3;", true, 0),
        ("V(a, c) <+ 0; I(a, c) <+ white_noise(1) + 0;", false, 1),
        ("I(a, c) <+ 1; V(a, c) <+ white_noise(1);", true, 1),
    ];
    for (body, is_potential, sources) in cases {
        let library = model(&format!("analog begin {body} end"));
        let outcome = run(&library.modules[0], &[], &[]);
        let drive = &outcome.drives[0];
        assert_eq!(
            (drive.is_potential, drive.value.noise.len()),
            (is_potential, sources),
            "{body}"
        );
    }
}

#[test]
fn a_derivative_by_a_node_potential_is_exact() {
    let library = model(
        "(* desc = \"slope\", units = \"S\" *) real g;
         analog begin
            g = ddx(sin(V(a, c)) * V(c), V(c));
            I(a, c) <+ g;
         end",
    );
    let module = &library.modules[0];
    let outcome = run(module, &[], &[0.5, 0.2]);
    let Value::Real(g) = variable(module, &outcome, "g") else { panic!() };
    near(g, 0.3_f64.sin() - 0.2 * 0.3_f64.cos());
    assert!(outcome.drives[0].value.still.slope(0).is_nan());
    let variable = &module.variables[0];
    assert!(variable.is_output);
    assert_eq!((variable.description.as_str(), variable.units.as_str()), ("slope", "S"));
}

#[test]
fn an_integral_is_an_unknown_with_its_own_equation() {
    let library = model("analog V(a, c) <+ 2 * idt(3 * V(a, c), 0.5);");
    let module = &library.modules[0];
    let device = Device::new(module, &[]).unwrap();
    let first = device.evaluate(&point(&device, &[1.0, 0.0])).unwrap();
    let integral = &first.integrals[0];
    near(integral.slope.value, 3.0);
    near(integral.slope.slope(0), 3.0);
    assert_eq!(integral.initial.as_ref().map(|initial| initial.value), Some(0.5));
    let at = device.unknown(Unknown::Integral(integral.expr));
    near(first.drives[0].value.still.slope(at), 2.0);
}

#[test]
fn an_indirect_contribution_gives_an_equation() {
    let library = model("electrical out; analog V(out) : V(a, c) == 0.25;");
    let outcome = run(&library.modules[0], &[], &[1.0, 0.5, 0.0]);
    let constraint = &outcome.constraints[0];
    assert!(constraint.is_potential);
    near(constraint.residual.still.value, 0.25);
    near(constraint.residual.still.slope(1), -1.0);
}

#[test]
fn a_time_derivative_in_a_product_with_a_voltage_is_reported() {
    let library = model("analog I(a, c) <+ V(a) * ddt(V(c));");
    let device = Device::new(&library.modules[0], &[]).unwrap();
    let why = device.evaluate(&device.point()).unwrap_err();
    assert!(why.message.contains("time derivative"), "{why}");
}

#[test]
fn parameters_have_defaults_ranges_aliases_and_units() {
    let library = model(
        "(* desc = \"length\", units = \"m\", type = \"instance\" *)
         parameter real l = 1u from (0:1] exclude 0.5 exclude (0.6:0.7);
         parameter real w = 2 * l;
         parameter string kind = \"n\" from '{\"n\", \"p\"};
         parameter integer level = 1 from [1:3] from '{7};
         localparam real area = l * w;
         aliasparam length = l;
         aliasparam m = $mfactor;
         real x;
         analog x = $param_given(l) + 10 * (kind == \"p\") + 100 * m;",
    );
    let module = &library.modules[0];
    let device = Device::new(module, &[("length", Value::Real(0.25))]).unwrap();
    assert_eq!(device.parameter("w"), Some(Value::Real(0.5)));
    assert_eq!(device.parameter("area"), Some(Value::Real(0.125)));
    let outcome = run(module, &[("l", Value::Real(1.0)), ("kind", Value::Text("p".into()))], &[]);
    assert_eq!(variable(module, &outcome, "x"), Value::Real(111.0));

    let l = &module.parameters[0];
    assert!(l.is_instance && l.is_type_declared);
    assert_eq!((l.description.as_str(), l.units.as_str()), ("length", "m"));
    assert_eq!(module.multiplier_aliases, ["m"]);
    let refused = [
        ("l", Value::Real(0.0)),
        ("l", Value::Real(0.5)),
        ("l", Value::Real(0.65)),
        ("l", Value::Real(1.1)),
        ("level", Value::Integer(5)),
        ("kind", Value::Text("x".into())),
        ("area", Value::Real(1.0)),
        ("nothing", Value::Real(1.0)),
    ];
    for (name, value) in refused {
        assert!(Device::new(module, &[(name, value.clone())]).is_err(), "{name} {value:?}");
    }
    for level in [1, 3, 7] {
        assert!(Device::new(module, &[("level", Value::Integer(level))]).is_ok());
    }
}

#[test]
fn a_parameter_without_type_takes_that_of_its_value() {
    let library = model("parameter a1 = 2; parameter b1 = 2.0; parameter c1 = \"s\"; analog ;");
    let types: Vec<_> =
        library.modules[0].parameters.iter().map(|known| known.value_type).collect();
    assert_eq!(types, [Type::Integer, Type::Real, Type::Text]);
    let fraction = [("a1", Value::Real(2.5))];
    assert!(Device::new(&library.modules[0], &fraction).is_err());
}

#[test]
fn events_and_analyses_depend_on_the_point() {
    let library = model(
        "integer first, last, tran, noise;
         analog begin
            @(initial_step) first = 1;
            @(final_step(\"tran\") or initial_step(\"ac\")) last = 1;
            tran = analysis(\"tran\", \"ic\");
            noise = analysis(\"noise\");
            $bound_step(1n); $bound_step(0.5n);
         end",
    );
    let module = &library.modules[0];
    let device = Device::new(module, &[]).unwrap();
    let mut state = device.point();
    let values = |state: &Point| {
        let outcome = device.evaluate(state).unwrap();
        assert_eq!(outcome.bound_step, Some(0.5e-9));
        ["first", "last", "tran", "noise"].map(|name| variable(module, &outcome, name))
    };
    assert_eq!(values(&state), [1, 0, 0, 0].map(Value::Integer));
    state.analyses = vec![ohmic_veriloga::form::Analysis::Transient];
    (state.is_first, state.is_last) = (false, true);
    assert_eq!(values(&state), [0, 1, 1, 0].map(Value::Integer));
}

#[test]
fn messages_have_their_values_in_place() {
    let library = model(
        "integer k = 42;
         analog begin
            $strobe(\"k = %d, %+5.1f%%\", k, 1.239, \" then %s\", \"text\", k);
            $warning(\"%m is hot: %g\", 1e-6);
            if (k > 100) $error(\"no\");
            $finish;
         end",
    );
    let outcome = run(&library.modules[0], &[], &[]);
    let expected = [
        (PrintKind::Strobe, "k = 42,  +1.2% then text42".to_owned()),
        (PrintKind::Warning, "m is hot: 1e-06".to_owned()),
    ];
    assert_eq!(outcome.messages, expected);
    assert!(outcome.is_finished);
}

#[test]
fn a_model_with_heat_uses_other_natures() {
    let library = library(
        "module heat(p, n, t); inout p, n, t; electrical p, n; thermal t;
         analog begin
            I(p, n) <+ V(p, n) * (1 + 0.01 * Temp(t));
            Pwr(t) <+ -V(p, n) * I(p, n) + Temp(t) / 100;
         end
         endmodule",
    );
    let module = &library.modules[0];
    let device = Device::new(module, &[]).unwrap();
    let mut state = point(&device, &[2.0, 0.0, 10.0]);
    state.values[device.unknown(Unknown::Flow(BranchId::new(0)))] = 2.2;
    let outcome = device.evaluate(&state).unwrap();
    near(outcome.drives[0].value.still.value, 2.2);
    near(outcome.drives[1].value.still.value, -4.3);
    assert_eq!(module.disciplines[1].flow.as_ref().map(|flow| flow.units.as_str()), Some("W"));
}

#[test]
fn terminals_can_be_read_and_asked_for() {
    let library = model(
        "real x; branch (<a>) into;
         analog begin
            x = 1; if ($port_connected(c)) x = 2;
            x = x + I(<a>) + 10 * I(into);
         end",
    );
    let module = &library.modules[0];
    let device = Device::new(module, &[]).unwrap();
    let mut state = device.point();
    state.connected[1] = false;
    state.values[device.unknown(Unknown::TerminalFlow(NodeId::new(0)))] = 0.5;
    let outcome = device.evaluate(&state).unwrap();
    assert_eq!(variable(module, &outcome, "x"), Value::Real(6.5));
}

#[test]
fn settings_have_defaults() {
    let body = "x = $simparam(\"gmin\", 1) + $simparam(\"unknown\", 3);";
    assert_eq!(result_of("real x;", body), Value::Real(3.0 + 1e-12));
    let library = model("real x; analog x = $simparam(\"unknown\");");
    let device = Device::new(&library.modules[0], &[]).unwrap();
    assert!(device.evaluate(&device.point()).is_err());
}

#[test]
fn an_endless_loop_and_a_wrong_index_stop() {
    for body in ["while (1) x = x + 1;", "x = y[4];", "x = 1 / x;", "y[-1] = 0;"] {
        let library = model(&format!("integer x; integer y[0:3]; analog begin {body} end"));
        let device = Device::new(&library.modules[0], &[]).unwrap();
        assert!(device.evaluate(&device.point()).is_err(), "{body}");
    }
}

#[test]
fn macros_take_arguments_and_choose_text() {
    let library = model(
        "`define ADD(x, y) ((x) + (y))
         `define TWICE(x) `ADD(x, x)
         `define LONG x = 1; \\
                      x = x + `TWICE(`ADD(1, 2)); // the last one \\
                      x = x * 2;
         `ifdef __OHMIC__
         real x;
         `elsif NOTHING
         \"open
         `else
         `include \"nothing.va\"
         `endif
         `undef ADD
         `ifndef ADD
         `define ADD(p, q) (p - q)
         `endif
         analog begin `LONG end",
    );
    let module = &library.modules[0];
    // The new `ADD` is used, since macros are replaced where they are used.
    assert_eq!(variable(module, &run(module, &[], &[]), "x"), Value::Real(2.0));
}

#[test]
fn setup_blocks_and_local_values_are_there() {
    let library = model(
        "real x; integer unused;
         analog initial x = 4;
         analog begin : top
            localparam real k = 2;
            x = x * k;
         end",
    );
    let module = &library.modules[0];
    assert_eq!(variable(module, &run(module, &[], &[]), "x"), Value::Real(8.0));
    assert_eq!(module.parameters[ParameterId::new(0).index()].name, "top.k");
    assert_eq!(module.variables[VariableId::new(1).index()].name, "unused");
    let text: Arc<str> = "n".into();
    assert_ne!(Value::Text(text), Value::Integer(1));
}
