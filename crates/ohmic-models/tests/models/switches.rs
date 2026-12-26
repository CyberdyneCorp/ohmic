//! Switches and their hysteresis.

use crate::circuit::{Circuit, Moment, STATIC};

/// Follows a control voltage step by step, as Newton iterations at successive
/// time points would, and reports whether the switch is on after each step.
fn follow(params: &str, flag: &str, controls: &[f64]) -> Vec<bool> {
    let deck = format!("s1 a 0 c 0 sm {flag}\n.model sm sw ron=1 roff=1meg {params}");
    let circuit = Circuit::new(&deck);
    let (a, c) = (circuit.index("a"), circuit.index("c"));
    let mut state = vec![0.0; circuit.topology.states];
    let mut first_iteration = true;
    let mut positions = Vec::new();
    for &control in controls {
        let mut x = vec![0.0; circuit.size()];
        x[c] = control;
        loop {
            let loads = circuit.load(&x, &state, Moment { first_iteration, ..STATIC });
            (state, first_iteration) = (loads.state, false);
            if !loads.limited {
                positions.push(loads.g[a][a] > 0.5);
                break;
            }
        }
    }
    positions
}

#[test]
fn positive_hysteresis_holds_inside_the_band() {
    let path = [0.0, 1.1, 1.3, 0.9, 0.7, 1.1];
    let on = follow("vt=1 vh=0.2", "", &path);
    assert_eq!(on, [false, false, true, true, false, false]);
    assert_eq!(follow("vt=1 vh=0.2", "on", &[1.1, 0.9, 0.7]), [true, true, false]);
}

#[test]
fn without_hysteresis_the_threshold_decides() {
    assert_eq!(follow("vt=1", "", &[0.9, 1.1, 0.9]), [false, true, false]);
}

/// ngspice: a negative value makes the switch act on entering the band.
#[test]
fn negative_hysteresis_acts_early() {
    let path = [0.0, 0.9, 1.1, 1.3, 1.1, 0.9, 0.7, 0.9];
    let on = follow("vt=1 vh=-0.2", "", &path);
    assert_eq!(on, [false, true, true, true, false, false, false, true]);
}

#[test]
fn a_change_asks_for_another_iteration() {
    let circuit = Circuit::new("s1 a 0 c 0 sm\n.model sm sw vt=1");
    let first = Moment { first_iteration: true, ..STATIC };
    let mut x = vec![0.0; circuit.size()];
    x[circuit.index("c")] = 2.0;
    let start = circuit.load(&x, &[0.0], first);
    assert!(start.limited);
    let moved = circuit.load(&x, &start.state, STATIC);
    assert!(moved.limited);
    assert!(!circuit.load(&x, &moved.state, STATIC).limited);
}

#[test]
fn a_current_controls_the_other_kind() {
    let circuit = Circuit::new(
        "v1 c 0 1\nr1 c 0 100\nv2 a 0 1\nw1 a 0 v1 wm\n.model wm csw it=-5m ih=1m ron=20",
    );
    let at = circuit.solve();
    // 10 mA flows out of the source, which is -10 mA through it: below the threshold.
    assert_eq!(circuit.query(&at, "w1", "g"), Some(1e-12));
    let mut reversed = circuit;
    reversed.set("v1", "dc", -1.0).unwrap();
    let at = reversed.solve();
    assert!((reversed.query(&at, "w1", "i").unwrap() - 0.05).abs() < 1e-12);
}

/// ngspice 47 gives these voltages between 1 kOhm to 1 V and the switch, with
/// `ngbehavior=psa`.
#[test]
fn smooth_switches_match_ngspice() {
    let deck = |control: f64| {
        format!(
            "v1 a 0 1\nvc c 0 {control}\nr1 a b 1k\ns1 b 0 c 0 sm\nr2 a d 1k\ns2 d 0 c 0 sn
             .model sm vswitch ron=10 roff=1meg von=2 voff=1\n.model sn vswitch von=0.5 voff=1.5"
        )
    };
    for (control, first, second) in [
        (0.9, 9.990_010e-1, 1.145_895e-1),
        (1.2, 9.966_996e-1, 9.806_136e-1),
        (1.6, 3.652_567e-1, 9.990_010e-1),
        (2.2, 9.900_990e-3, 9.990_010e-1),
    ] {
        let circuit = Circuit::new(&deck(control));
        let at = circuit.solve();
        for (node, expected) in [("b", first), ("d", second)] {
            let found = at.x[circuit.index(node)];
            assert!((found / expected - 1.0).abs() < 1e-6, "{node} at {control} V: {found}");
        }
    }
}

#[test]
fn a_current_moves_a_smooth_switch() {
    let circuit = Circuit::new(
        "i1 0 c 0.5m\nv1 c 0 0\nv2 a 0 1\nw1 a 0 v1 wm\n.model wm iswitch ron=1 roff=1meg",
    );
    // Half of the way from `ioff` to `ion` is the geometric mean.
    let at = circuit.solve();
    assert!((circuit.query(&at, "w1", "g").unwrap() / 1e-3 - 1.0).abs() < 1e-9);
}
