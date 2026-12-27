//! The GaAs transistor against the equations of the *PSpice Reference Guide* of
//! 31 May 2000, written here as in the guide.

use crate::circuit::{Circuit, Solution};

const THERMAL: f64 = 1.380_649e-23 * 300.15 / 1.602_176_634e-19;

#[track_caller]
fn assert_close(found: f64, expected: f64, tolerance: f64) {
    assert!(
        (found - expected).abs() <= tolerance * expected.abs().max(1e-12),
        "{found:e} instead of {expected:e}"
    );
}

fn at_work(vds: f64, vgs: f64, instance: &str, model: &str, celsius: f64) -> (Circuit, Solution) {
    let deck =
        format!("vd d 0 {vds}\nvg g 0 {vgs}\nb1 d g 0 m {instance}\n.model m gasfet {model}");
    let circuit = Circuit::at(&deck, celsius);
    let at = circuit.solve();
    (circuit, at)
}

fn value(vds: f64, vgs: f64, model: &str, name: &str) -> f64 {
    let (circuit, at) = at_work(vds, vgs, "", model, 27.0);
    circuit.query(&at, "b1", name).unwrap()
}

/// `Kt` of the levels 2 and 3.
fn cubic(x: f64) -> f64 {
    if x < 3.0 { 1.0 - (1.0 - x / 3.0).powi(3) } else { 1.0 }
}

/// Points in the linear region, in saturation and near cut-off.
const POINTS: [(f64, f64); 5] = [(0.2, 0.0), (0.5, -0.5), (3.0, 0.2), (5.0, -1.0), (6.0, -1.25)];

/// `gmin` across the gate junctions adds about 1e-11 A.
#[test]
fn currents_follow_the_guide() {
    for (vds, vgs) in POINTS {
        let level_1 = 2e-3 * (1.0 + 0.05 * vds) * (vgs + 1.3f64).powi(2) * (2.5 * vds).tanh();
        let model = "vto=-1.3 beta=2m alpha=2.5 lambda=0.05";
        assert_close(value(vds, vgs, model, "id"), level_1, 3e-6);

        let drive = vgs + 1.3;
        let level_2 =
            2e-3 * (1.0 + 0.05 * vds) * drive * drive * cubic(2.5 * vds) / (1.0 + 0.4 * drive);
        let model = "level=2 vto=-1.3 beta=2m alpha=2.5 lambda=0.05 b=0.4";
        assert_close(value(vds, vgs, model, "id"), level_2, 3e-6);

        let drive = vgs + 1.3 + 0.04 * vds;
        let limited = |current: f64| current / (1.0 + 0.7 * vds * current);
        let level_3 = limited(2e-3 * drive.powf(2.2) * cubic(2.5 * vds));
        let model = "level=3 vto=-1.3 beta=2m alpha=2.5 q=2.2 gamma=0.04 delta=0.7";
        assert_close(value(vds, vgs, model, "id"), level_3, 3e-6);

        let x = 2.5 * vds;
        let slope = 2.2 * (1.3 + 0.1 * vds) * THERMAL;
        let soft = slope * ((drive / slope).exp() + 1.0).ln();
        let level_5 = limited(2e-3 * soft.powf(2.2) * x / (1.0 + x * x).sqrt());
        let model = "level=5 vto=-1.3 beta=2m alpha=2.5 q=2.2 gamma=0.04 delta=0.7 ng=1.3 nd=0.1";
        assert_close(value(vds, vgs, model, "id"), level_5, 3e-6);
    }
}

#[test]
fn defaults_are_those_of_the_guide() {
    let saturated = |level: i32| value(5.0, -1.0, &format!("level={level}"), "id");
    assert_close(saturated(1), 0.1 * 1.5 * 1.5 * 10.0f64.tanh(), 1e-9);
    assert_close(saturated(2), 0.1 * 1.5 * 1.5 / (1.0 + 0.3 * 1.5), 1e-9);
    assert_close(saturated(3), 0.1 * 1.5 * 1.5, 1e-9);
    assert_close(saturated(5), 0.1 * 1.5 * 1.5 * 10.0 / 101.0f64.sqrt(), 1e-9);
    // Level 4 with `xi = 1000`, `z = 0.5` and no subthreshold current is a square law.
    assert_close(saturated(4), 0.1 * 1.5 * 1.5, 1e-3);
}

/// `dvt` and `dvtt` move `vto`, and `btrk` lets `beta` follow.
#[test]
fn trackers_move_threshold_and_gain() {
    let moved = "level=3 vto=-1.3 beta=2m dvt=0.1 dvtt=0.2 btrk=1m";
    let direct = "level=3 vto=-1 beta=2.3m";
    assert_close(value(3.0, 0.0, moved, "id"), value(3.0, 0.0, direct, "id"), 1e-12);
}

#[test]
fn only_the_subthreshold_slope_conducts_below_threshold() {
    let below = |model: &str| value(2.0, -2.0, &format!("vto=-1.5 beta=1m {model}"), "id");
    for model in ["level=1", "level=2", "level=3", "level=5"] {
        assert!(below(model) < 1e-10, "{model}");
    }
    assert!(below("level=5 ng=3") > 1e-8);
}

#[test]
fn drain_and_source_exchange_their_roles() {
    for model in ["", "level=2", "level=3 gamma=0.1", "level=4 lfgam=0.1", "level=5 ng=1 gamma=0.1"]
    {
        let forward = value(1.0, -0.5, model, "id");
        // The same transistor from its other end: the gate is 0.5 V below the new source.
        let reverse = value(-1.0, -1.5, model, "id");
        assert_close(-reverse, forward, 1e-6);
    }
}

/// The capacitances that the guide defines as derivatives of the gate charge.
#[test]
fn capacitances_follow_the_guide() {
    let half = |x: f64, width: f64| 0.5 * (1.0 + x / x.hypot(width));
    for (vgs, vds) in [(-0.3f64, 0.1f64), (-1.4, 2.0), (0.6, 0.5), (-2.0, 3.0)] {
        for level in [2, 3, 5] {
            let model = format!(
                "level={level} vto=-1.5 alpha=2.5 vbi=0.9 cgs=2p cgd=0.5p vdelta=0.25 vmax=0.55"
            );
            let vgd = vgs - vds;
            let highest = 0.5 * (vgs + vgd + vds.hypot(0.4));
            let vn = (0.5 * (highest - 1.5 + (highest + 1.5).hypot(0.25))).min(0.55);
            let k1 = half(highest + 1.5, 0.25);
            let (k2, k3) = (half(vds, 0.4), half(-vds, 0.4));
            let layer = k1 / (1.0 - vn / 0.9).sqrt();
            let cgs = 2e-12 * k2 * layer + 0.5e-12 * k3;
            let cgd = 2e-12 * k3 * layer + 0.5e-12 * k2;
            assert_close(value(vds, vgs, &model, "cgs") * 1e12, cgs * 1e12, 1e-9);
            assert_close(value(vds, vgs, &model, "cgd") * 1e12, cgd * 1e12, 1e-9);
        }
        let layer = |v: f64| {
            if v < 0.4 * 0.9 {
                (1.0 - v / 0.9).powf(-0.3)
            } else {
                0.6f64.powf(-1.3) * (1.0 - 0.4 * 1.3 + 0.3 * v / 0.9)
            }
        };
        let model = "level=1 vbi=0.9 m=0.3 fc=0.4 cgs=2p cgd=0.5p";
        assert_close(value(vds, vgs, model, "cgs") * 1e12, 2.0 * layer(vgs), 1e-9);
        assert_close(value(vds, vgs, model, "cgd") * 1e12, 0.5 * layer(vgs - vds), 1e-9);
    }
}

#[test]
fn a_hot_transistor_follows_the_guide() {
    let hot = |model: &str, name: &str| {
        let (circuit, at) = at_work(4.0, -0.5, "", model, 127.0);
        circuit.query(&at, "b1", name).unwrap()
    };
    let gain = 1.01f64.powf(-0.5 * 100.0);
    let drive: f64 = 1.5 - 0.5 - 2e-3 * 100.0;
    let warm = "vto=-1.5 beta=2m vtotc=2m betatce=-0.5";
    for level in [1, 3] {
        let current = 2e-3 * gain * (1.5 - 0.5 - 0.2f64).powi(2);
        assert_close(hot(&format!("level={level} {warm}"), "id"), current, 1e-5);
    }
    let x = 2.0 * 1.01f64.powf(0.2 * 100.0) * 4.0;
    let level_5 = 2e-3 * gain * (drive + 1e-3 * 100.0 * 4.0).powi(2) * x / (1.0 + x * x).sqrt();
    assert_close(hot(&format!("level=5 {warm} alphatce=0.2 gammatc=1m"), "id"), level_5, 1e-6);

    // Far below threshold the drain side of the gate has `cgd` alone.
    let (circuit, at) = at_work(4.0, -9.0, "", "level=5 cgd=1p cgdtce=2m", 127.0);
    assert_close(circuit.query(&at, "b1", "cgd").unwrap() * 1e12, 1.2, 1e-2);

    // The capacitances of level 4 change from `tnom` on, whatever that is. Without
    // `cgs` the charge of the drain side is half of `cgd` at 0 V.
    let gap = |kelvin: f64| 1.16 - 7.02e-4 * kelvin * kelvin / (kelvin + 1108.0);
    let (cold, warm) = (373.15, 400.15);
    let ratio = warm / cold;
    let potential =
        ratio * (0.9 - gap(cold)) + gap(warm) - 3.0 * THERMAL * warm / 300.15 * ratio.ln();
    let factor = 1.0 + 0.5 * (4e-4 * (warm - cold) + 1.0 - potential / 0.9);
    let (circuit, at) = at_work(0.0, -1.0, "", "level=4 vbi=0.9 cgd=2p tnom=100", 127.0);
    assert_close(circuit.query(&at, "b1", "cgd").unwrap() * 1e12, factor, 1e-6);

    let forward = |celsius| {
        let (circuit, at) = at_work(0.0, 0.4, "", "n=1.2 eg=1.4 xti=2", celsius);
        circuit.query(&at, "b1", "igs").unwrap() - 0.4e-12
    };
    let vt = THERMAL * 400.15 / 300.15;
    let is = 1e-14
        * ((400.15 / 300.15 - 1.0) * 1.4 / (1.2 * vt)).exp()
        * (400.15f64 / 300.15).powf(2.0 / 1.2);
    assert_close(forward(127.0), is * ((0.4 / (1.2 * vt)).exp() - 1.0), 1e-6);
}

/// The area does not divide the gate resistance, but more devices do.
#[test]
fn leads_and_multiplicity() {
    for level in 1..=5 {
        let model = format!("level={level} rd=8 rs=4 rg=6 trg1=0.01 trd1=0.02 trs1=0.03 kf=1e-12");
        let (circuit, at) = at_work(2.0, -1.0, "area=2 m=3", &model, 37.0);
        let sources = circuit.noise_sources(&at);
        let white = |name: &str| {
            let found = sources.iter().find(|source| source.name.ends_with(name));
            found.unwrap_or_else(|| panic!("no {name}")).white
        };
        let heat = 4.0 * 1.380_649e-23 * 310.15;
        assert_close(white("thermal_rd") * 1e20, heat * 6.0 / (8.0 * 1.2) * 1e20, 1e-6);
        assert_close(white("thermal_rs") * 1e20, heat * 6.0 / (4.0 * 1.3) * 1e20, 1e-6);
        assert_close(white("thermal_rg") * 1e20, heat * 3.0 / (6.0 * 1.1) * 1e20, 1e-6);
        let gm = circuit.query(&at, "b1", "gm").unwrap();
        assert_close(white("thermal_channel") * 1e20, heat * 2.0 / 3.0 * gm * 1e20, 1e-6);
        let flicker: f64 = sources.iter().map(|source| source.flicker).sum();
        let id = circuit.query(&at, "b1", "id").unwrap();
        assert_close(flicker * 1e12, 1e-12 * id * 1e12, 1e-6);
        let (one, alone) = at_work(2.0, -1.0, "area=2", &model, 37.0);
        assert_close(id, 3.0 * one.query(&alone, "b1", "id").unwrap(), 1e-6);
    }
}

/// `tau` turns the phase of the gain by `omega tau` and leaves its size.
#[test]
fn a_late_channel_turns_the_phase() {
    for level in [1, 2, 3, 5] {
        let deck =
            format!("vd d 0 3\nvg g 0 -1 ac 1\nb1 d g 0 m\n.model m gasfet level={level} tau=10p");
        let circuit = Circuit::new(&deck);
        let at = circuit.solve();
        let gm = circuit.query(&at, "b1", "gm").unwrap();
        let gain = -circuit.ac(&at, 1e9)[circuit.index("vd")];
        assert_close(gain.norm(), gm, 1e-3);
        assert_close(-gain.arg(), std::f64::consts::TAU * 1e9 * 10e-12, 1e-2);
    }
}
