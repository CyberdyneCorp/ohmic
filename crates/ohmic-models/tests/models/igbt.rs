//! The IGBT against the equations that A. R. Hefner published, written here as in
//! *An Experimentally Verified IGBT Model Implemented in the Saber Circuit
//! Simulator*, IEEE Transactions on Power Electronics 9, 1994, in centimetres.

use crate::circuit::{Circuit, STATIC, Solution};

const CHARGE: f64 = 1.602_176_634e-19;
const BOLTZMANN: f64 = 1.380_649e-23;
const KELVIN: f64 = 300.15;
/// The defaults of the PSpice Reference Guide.
const AREA: f64 = 0.1;
const OVERLAP: f64 = 0.05;
const WIDTH: f64 = 9e-3;
const DOPING: f64 = 2e14;
const LIFETIME: f64 = 7.1e-6;
const ELECTRONS: f64 = 1500.0;
const HOLES: f64 = 450.0;
const SILICON: f64 = 1.05e-12;

fn thermal() -> f64 {
    BOLTZMANN * KELVIN / CHARGE
}

fn intrinsic(kelvin: f64) -> f64 {
    3.88e16 * kelvin.powf(1.5) * (-7000.0 / kelvin).exp()
}

/// The width of the depletion layer at a voltage.
fn depleted(volts: f64) -> f64 {
    (2.0 * SILICON * (volts + 0.6) / (CHARGE * DOPING)).sqrt()
}

#[track_caller]
fn assert_close(found: f64, expected: f64, tolerance: f64) {
    assert!(
        (found - expected).abs() <= tolerance * expected.abs(),
        "{found:e} instead of {expected:e}"
    );
}

/// A transistor between sources of `vce` and `vge`.
fn at_work(vce: f64, vge: f64, instance: &str, model: &str, celsius: f64) -> (Circuit, Solution) {
    let deck = format!("vc c 0 {vce}\nvg g 0 {vge}\nz1 c g 0 m {instance}\n.model m nigbt {model}");
    let circuit = Circuit::at(&deck, celsius);
    let at = circuit.solve();
    (circuit, at)
}

#[test]
fn every_static_current_follows_the_paper() {
    let b = ELECTRONS / HOLES;
    let ambipolar = 2.0 * thermal() * ELECTRONS * HOLES / (ELECTRONS + HOLES);
    let length = (ambipolar * LIFETIME).sqrt();
    let ni = intrinsic(KELVIN);
    for (vce, vge) in [(1.2, 15.0), (3.0, 8.0), (10.0, 9.0), (250.0, 7.0)] {
        let (circuit, at) = at_work(vce, vge, "", "", 27.0);
        let get = |name: &str| circuit.query(&at, "z1", name).unwrap();
        let (vds, veb, stored) = (get("vds"), get("veb"), get("qeb"));
        assert_close(vds + veb + get("ic") * get("rb"), vce, 1e-9);

        let drive = vge - 4.7;
        let channel =
            if vds <= drive { drive * vds - vds * vds / 2.0 } else { drive * drive / 2.0 };
        assert_close(get("imos"), 0.38 * channel / (1.0 + 0.02 * drive), 1e-9);

        // Charge, width and background of the base, and the carriers at its end.
        let width = WIDTH - depleted(vds);
        let background = CHARGE * AREA * width * DOPING;
        let half = (width / (2.0 * length)).tanh();
        let density = stored / (CHARGE * AREA * length * half);
        let volts = ((density / ni.powi(2) + 1.0 / DOPING) * (DOPING + density)).ln()
            - 2.0 / (1.0 + b) * ((density + DOPING) / DOPING).ln();
        assert_close(veb, thermal() * volts, 1e-6);

        let diffusion = 4.0 * HOLES * thermal() / width.powi(2) * b / (1.0 + b) * stored;
        assert_close(get("icss"), get("ic") / (1.0 + b) + diffusion, 1e-9);
        let emitter = 6.5e-13 * AREA * (KELVIN / KELVIN).sqrt();
        let injected = 4.0 * (stored / background).powi(2) * (DOPING / ni).powi(2) * emitter;
        assert_close(get("ibss"), stored / LIFETIME + injected, 1e-6);

        let mobility = ELECTRONS + HOLES * stored / (stored + background);
        let steep = density / (width / length).sinh();
        let root = DOPING.hypot(steep);
        let effective =
            width / (2.0 * length) * root / (root * half / (DOPING + steep * half)).atanh();
        assert_close(get("rb"), width / (CHARGE * mobility * AREA * effective), 1e-6);

        let breakdown = 5.34e13 * DOPING.powf(-0.75) * (KELVIN / 300.0).powf(0.35);
        let gain = 1.0 / (1.0 - (vds / breakdown).powi(4));
        let generated = CHARGE * ni * AREA * (depleted(vds) - depleted(0.0)) / LIFETIME;
        let multiplied = (gain - 1.0) * (get("imos") + get("icss")) + gain * generated;
        assert!((get("imult") - multiplied).abs() < 1e-9 * get("ic"));
        assert_close(get("ic"), get("imos") + get("icss") + get("imult"), 1e-9);
    }
}

/// Without injection into the emitter the base and the collector current depend
/// on the stored charge alone, so their ratio is a matter of `tau` and the width.
#[test]
fn the_steady_gain_has_a_closed_form() {
    for lifetime in [0.3e-6, 7.1e-6] {
        let model = format!("jsne=0 tau={lifetime}");
        let (circuit, at) = at_work(100.0, 7.0, "", &model, 27.0);
        let get = |name: &str| circuit.query(&at, "z1", name).unwrap();
        let width = WIDTH - depleted(get("vds"));
        let b = ELECTRONS / HOLES;
        // With `IT = Icss + Ibss` and `Icss = IT/(1+b) + b/(1+b) 4 Dp Q/W²`.
        let gain = 1.0 / b + 4.0 * HOLES * thermal() * lifetime / width.powi(2);
        assert_close(get("icss") / get("ibss"), gain, 1e-6);
    }
}

/// A blocking transistor is a depletion layer below the body and one, behind the
/// oxide, below the gate.
#[test]
fn capacitances_of_a_blocking_transistor() {
    for vce in [5.0, 50.0, 400.0] {
        let (circuit, at) = at_work(vce, 0.0, "", "", 27.0);
        let get = |name: &str| circuit.query(&at, "z1", name).unwrap();
        let vds = get("vds");
        let body = (AREA - OVERLAP) * SILICON / depleted(vds);
        assert_close(get("cds"), body, 1e-9);
        let layer = (2.0 * SILICON * (vds + 1e-3) / (CHARGE * DOPING)).sqrt();
        let (oxide, silicon) = (3.5e-8 * OVERLAP, SILICON * OVERLAP / layer);
        assert_close(get("cgc"), oxide * silicon / (oxide + silicon), 1e-9);
        assert_close(get("cge"), 1.24e-8 * (AREA - OVERLAP), 1e-9);
    }
    // Below a gate that is more positive than the drain there is only the oxide.
    let (circuit, at) = at_work(1.0, 15.0, "", "", 27.0);
    assert_close(circuit.query(&at, "z1", "cgc").unwrap(), 3.5e-8 * OVERLAP, 1e-9);
}

/// Hefner and Diebolt, figure 9: the curves of the model at 10 V, read from the
/// print to about 0.1 A. With the defaults of the guide the currents are 8 % to 16 %
/// lower. A threshold 0.2 V lower brings them to the print. The effects that only
/// the paper has, collisions between carriers and their charge in the depletion
/// layer, raise the current by 3 % at most.
#[test]
fn output_curves_are_near_the_published_ones() {
    for (vge, amperes) in [(6.0, 1.6), (7.0, 3.6), (8.0, 6.2), (9.0, 9.1)] {
        let (circuit, at) = at_work(10.0, vge, "", "", 27.0);
        let ratio = circuit.query(&at, "z1", "ic").unwrap() / amperes;
        assert!((0.83..0.94).contains(&ratio), "{ratio} at {vge} V");
        let (circuit, at) = at_work(10.0, vge, "", "vt=4.5", 27.0);
        assert_close(circuit.query(&at, "z1", "ic").unwrap(), amperes, 0.06);
    }
}

/// Table II of Hefner, *A Dynamic Electro-Thermal Model for the IGBT*, IEEE
/// Transactions on Industry Applications 30, 1994.
#[test]
fn a_hot_transistor_follows_the_published_laws() {
    let hot: f64 = 398.15;
    let ratio = hot / KELVIN;
    let (circuit, at) = at_work(100.0, 7.0, "", "jsne=0", 125.0);
    let get = |name: &str| circuit.query(&at, "z1", name).unwrap();
    let drive = 7.0 - (4.7 - 9e-3 * (hot - KELVIN));
    let channel = 0.38 * ratio.powf(-0.8) * drive * drive / 2.0 / (1.0 + 0.02 * drive);
    assert_close(get("imos"), channel, 1e-9);
    assert_close(get("qeb") / get("ibss"), LIFETIME * ratio.powf(1.5), 1e-9);
    let width = WIDTH - depleted(get("vds"));
    let holes = 4.0 * HOLES * ratio.powf(-2.5) * BOLTZMANN * hot / CHARGE;
    let gain = HOLES / ELECTRONS + holes * LIFETIME * ratio.powf(1.5) / width.powi(2);
    assert_close(get("icss") / get("ibss"), gain, 1e-6);
    // The leakage of a blocking transistor grows with the intrinsic density.
    let leak = |celsius| {
        let (circuit, at) = at_work(100.0, 0.0, "", "", celsius);
        circuit.query(&at, "z1", "imult").unwrap()
    };
    let expected = intrinsic(hot) / intrinsic(KELVIN) * ratio.powf(-1.5);
    assert_close(leak(125.0) / leak(27.0), expected, 0.05);
}

/// With an open base the transistor breaks down where the multiplied collector
/// current feeds the whole base: `(M - 1) Icss = Ibss`, far below `BVcbo`.
#[test]
fn breakdown_is_that_of_an_open_base() {
    let deck = "vs s 0 600\nr1 s c 10k\nvg g 0 0\nz1 c g 0 m\n.model m nigbt jsne=0 bvf=0.5";
    let circuit = Circuit::new(deck);
    let at = circuit.solve();
    let vds = circuit.query(&at, "z1", "vds").unwrap();
    let breakdown = 0.5 * 5.34e13 * DOPING.powf(-0.75) * (KELVIN / 300.0).powf(0.35);
    let excess = |vds: f64| {
        let width = WIDTH - depleted(vds);
        let gain = HOLES / ELECTRONS + 4.0 * HOLES * thermal() * LIFETIME / width.powi(2);
        gain * (1.0 / (1.0 - (vds / breakdown).powi(4)) - 1.0) - 1.0
    };
    let (mut low, mut high) = (0.0, 0.9 * breakdown);
    for _ in 0..60 {
        let middle = 0.5 * (low + high);
        if excess(middle) < 0.0 { low = middle } else { high = middle }
    }
    assert_close(vds, low, 1e-3);
    assert!(vds < 0.6 * breakdown);
}

/// Parameters of the element come before those of the card, may change later,
/// and `m` is the same as so many transistors.
#[test]
fn the_element_overrides_its_card() {
    let ic = |circuit: &Circuit| circuit.query(&circuit.solve(), "z1", "ic").unwrap();
    let (own, _) = at_work(5.0, 9.0, "area=2e-5 agd=8e-6 wb=8e-5 kp=0.5 tau=2u", "", 27.0);
    let (card, _) = at_work(5.0, 9.0, "", "area=2e-5 agd=8e-6 wb=8e-5 kp=0.5 tau=2e-6", 27.0);
    assert_close(ic(&own), ic(&card), 1e-12);
    let (mut changed, _) = at_work(5.0, 9.0, "", "", 27.0);
    assert!(changed.set("z1", "area", -1.0).is_err());
    for (name, value) in [("area", 2e-5), ("agd", 8e-6), ("wb", 8e-5), ("kp", 0.5), ("tau", 2e-6)] {
        assert!(changed.set("z1", name, value).unwrap());
        assert_close(changed.query(&changed.solve(), "z1", name).unwrap(), value, 1e-12);
    }
    assert_close(ic(&changed), ic(&own), 1e-12);
    let (one, _) = at_work(5.0, 9.0, "", "", 27.0);
    let (three, at) = at_work(5.0, 9.0, "m=3", "", 27.0);
    assert_close(ic(&three), 3.0 * ic(&one), 1e-9);
    let single = Circuit::load(&one, &one.solve().x, &one.solve().state, STATIC);
    let triple = three.load(&at.x, &at.state, STATIC);
    let gate = one.index("g");
    assert_close(triple.q[gate], 3.0 * single.q[gate], 1e-9);
}

/// The channel and the bipolar currents make noise. In a blocking transistor only
/// the resistance does, whose noise finds no way out.
#[test]
fn noise_of_the_currents() {
    let deck = "vc s 0 50\nr1 s c 1\nvg g 0 7 ac 1\nz1 c g 0 m\n.model m nigbt kfn=1e-9 afn=1.5";
    let circuit = Circuit::new(deck);
    let at = circuit.solve();
    let get = |name: &str| circuit.query(&at, "z1", name).unwrap();
    let white = |name: &str| {
        let sources = circuit.noise_sources(&at);
        let found = sources.iter().find(|source| source.name.ends_with(name));
        found.unwrap_or_else(|| panic!("no {name}")).white
    };
    let heat = 4.0 * BOLTZMANN * KELVIN;
    assert_close(white("thermal_rb"), heat / get("rb"), 1e-6);
    assert_close(white("thermal_channel"), heat * 2.0 / 3.0 * get("gm"), 1e-6);
    assert_close(white("shot_collector"), 2.0 * CHARGE * get("icss"), 1e-6);
    assert_close(white("shot_base"), 2.0 * CHARGE * get("ibss"), 1e-6);
    let flicker: f64 = circuit.noise_sources(&at).iter().map(|source| source.flicker).sum();
    assert_close(flicker, 1e-9 * get("imos").powf(1.5), 1e-6);
}
