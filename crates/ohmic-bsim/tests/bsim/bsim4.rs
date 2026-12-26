//! BSIM4.

use crate::transistor::{Transistor, assert_near};

/// Parameters of the cards in these tests. The rest are defaults.
const BASE: &str = "toxe=2n toxp=1.6n dtox=0.4n vth0=0.38 k1=0.45 k2=0.015 dvt0=1.2 dvt1=1.8 \
    ndep=2e18 nsd=1e20 ngate=1.5e20 xj=30n lint=4n wint=6n u0=0.04 ua=0.8n ub=1.5e-18 uc=20p \
    vsat=1.1e5 a0=1.1 ags=0.1 keta=-0.03 voff=-0.1 nfactor=1.5 eta0=0.01 etab=-0.01 dsub=0.3 \
    minv=0.1 pclm=0.8 pdiblc1=0.1 pdiblc2=1m drout=0.4 pscbe1=6e8 pscbe2=10n rdsw=150 rsw=70 \
    rdw=80 prwg=0.1 prwb=0.02 pdits=0.05 pditsd=0.3 pditsl=1e5 dvtp0=1n dvtp1=0.1 aigc=0.014 \
    bigc=2m cigc=2m aigs=0.012 aigd=0.011 toxref=2n cgso=0.1n cgdo=0.12n cgbo=20p cgsl=50p \
    cgdl=60p cjs=1m cjd=1.1m cjsws=80p cjswgs=0.2n rshg=5 ute=-1.2 kt1=-0.2 kt2=-0.03";

/// What changes for a p-channel transistor.
const SIGNS: &str = "vth0=-0.36 u0=0.012";

/// What ngspice 47 gives.
struct Reference {
    card: &'static str,
    instance: &'static str,
    temp: f64,
    /// Voltages of drain, gate, source and bulk.
    at: [f64; 4],
    /// Currents into these terminals.
    currents: [f64; 4],
    /// Capacitances between gate and gate, drain and gate, gate and drain, bulk
    /// and bulk, and drain and drain.
    charging: [f64; 5],
}

fn card(more: &str) -> String {
    let (kind, more) = more.split_once(' ').unwrap_or((more, ""));
    let signs = if kind == "pmos" { SIGNS } else { "" };
    format!("{kind} level=54 {BASE} {signs} {more}")
}

const REFERENCES: &[Reference] = &[
    Reference {
        card: "nmos ",
        instance: "w=2u l=0.09u",
        temp: 27.0,
        at: [1.0, 0.8, 0.0, 0.0],
        currents: [1.875340e-5, 0.0, -1.875340e-5, -1.000000e-12],
        charging: [2.646155e-15, 9.802009e-16, 5.516334e-16, 1.590454e-15, 9.956156e-16],
    },
    Reference {
        card: "pmos ",
        instance: "w=2u l=0.09u nf=2",
        temp: 27.0,
        at: [-1.0, -0.8, 0.0, 0.1],
        currents: [-4.073221e-6, 0.0, 4.073220e-6, 1.200000e-12],
        charging: [2.450346e-15, 9.067188e-16, 5.484338e-16, 1.406973e-15, 8.588761e-16],
    },
    Reference {
        card: "nmos rdsmod=1 rgatemod=1 rbodymod=1",
        instance: "w=3u l=0.06u nf=3",
        temp: 85.0,
        at: [0.6, 1.1, 0.0, -0.3],
        currents: [1.191215e-4, 0.0, -1.191215e-4, -1.199434e-12],
        charging: [3.572452e-15, 1.568299e-15, 8.688188e-16, 1.624663e-15, 1.424720e-15],
    },
    Reference {
        card: "nmos rgatemod=2 xrcrg1=8 rbodymod=2 igcmod=2 igbmod=1",
        instance: "w=4u l=0.12u nf=2",
        temp: 27.0,
        at: [0.05, 1.2, 0.0, 0.0],
        currents: [1.722626e-4, 1.386530e-9, -1.722640e-4, -4.085738e-13],
        charging: [9.559453e-15, 4.850906e-15, 4.492255e-15, 3.776277e-15, 7.250435e-15],
    },
    Reference {
        card: "pmos rgatemod=3 rsh=20 igcmod=1 igbmod=1",
        instance: "w=1u l=0.09u nrd=2 nrs=1",
        temp: 27.0,
        at: [-0.4, -1.2, 0.0, 0.0],
        currents: [-6.438467e-5, -3.050338e-14, 6.438467e-5, 4.246050e-13],
        charging: [1.710421e-15, 7.548731e-16, 2.959500e-16, 7.978335e-16, 5.487988e-16],
    },
    Reference {
        card: "nmos mobmod=1 capmod=0 xpart=0",
        instance: "w=1u l=0.2u",
        temp: 27.0,
        at: [1.2, 0.9, 0.0, -0.5],
        currents: [2.391800e-5, 0.0, -2.391800e-5, -2.200000e-12],
        charging: [2.912752e-15, 1.026491e-15, 2.337452e-16, 9.491041e-16, 4.330716e-16],
    },
    Reference {
        card: "nmos mobmod=2 capmod=1 xpart=1",
        instance: "w=1u l=0.2u",
        temp: -40.0,
        at: [1.2, 0.3, 0.0, 0.0],
        currents: [1.200733e-12, 0.0, -7.331287e-16, -1.200000e-12],
        charging: [1.251933e-15, 2.570127e-16, 2.570127e-16, 1.249417e-15, 4.702757e-16],
    },
    Reference {
        card: "nmos mobmod=3 xpart=0.5 cvchargemod=1",
        instance: "w=1u l=0.2u",
        temp: 27.0,
        at: [0.3, 0.9, 0.0, 0.0],
        currents: [1.108122e-4, 0.0, -1.108122e-4, -3.000000e-13],
        charging: [3.926284e-15, 1.728161e-15, 3.041945e-16, 1.203440e-15, 5.582877e-16],
    },
    Reference {
        card: "nmos mobmod=5 tempmod=2 at=1e-3",
        instance: "w=1u l=0.1u",
        temp: 125.0,
        at: [0.0, 0.9, 0.7, -0.2],
        currents: [-4.197172e-5, 0.0, 4.197172e-5, -1.100000e-12],
        charging: [1.721189e-15, 8.286736e-16, 1.389809e-15, 7.920650e-16, 1.231954e-15],
    },
    Reference {
        card: "nmos mobmod=6 tempmod=3 at=1e-3 up=10 lp=20n",
        instance: "w=1u l=0.1u",
        temp: 0.0,
        at: [1.0, -0.6, 0.0, 0.0],
        currents: [1.000000e-12, 0.0, -1.772073e-28, -1.000000e-12],
        charging: [1.737226e-15, 2.514653e-16, 2.514653e-16, 1.743670e-15, 4.715425e-16],
    },
    Reference {
        card: "nmos agidl=1e-9 bgidl=2e9 agisl=2e-9 bgisl=1.8e9 alpha0=1e-7 alpha1=0.5 beta0=15",
        instance: "w=1u l=0.09u",
        temp: 27.0,
        at: [1.5, -0.4, 0.0, -0.2],
        currents: [4.707109e-12, 0.0, 2.000000e-13, -4.907109e-12],
        charging: [1.047064e-15, 2.500579e-16, 2.500579e-16, 1.014800e-15, 4.493843e-16],
    },
    Reference {
        card: "nmos gidlmod=1 agidl=1e-9 bgidl=2e9 rgidl=0.9 kgidl=0.1 fgidl=0.5",
        instance: "w=1u l=0.09u",
        temp: 27.0,
        at: [1.5, -0.2, 0.0, -0.2],
        currents: [1.865641e-12, 0.0, 1.999929e-13, -2.065634e-12],
        charging: [9.446038e-16, 2.509564e-16, 2.509564e-16, 9.046495e-16, 4.502829e-16],
    },
    Reference {
        card: "nmos diomod=0 jsd=1u",
        instance: "w=1u l=0.09u ad=1p pd=3u as=1p ps=3u",
        temp: 27.0,
        at: [0.0, 0.5, 0.0, 0.6],
        currents: [-1.188034e-8, 0.0, -1.187975e-6, 1.199855e-6],
        charging: [1.140516e-15, 3.826588e-16, 3.659746e-16, 4.121592e-15, 2.292042e-15],
    },
    Reference {
        card: "nmos diomod=1 jss=1u",
        instance: "w=1u l=0.09u ad=1p pd=3u as=1p ps=3u",
        temp: 27.0,
        at: [0.1, 0.5, 0.0, 0.7],
        currents: [2.001975e-6, 0.0, -2.581324e-6, 5.793492e-7],
        charging: [1.304080e-15, 4.130610e-16, 2.946583e-16, 4.259894e-15, 2.157351e-15],
    },
    Reference {
        card: "nmos diomod=2 bvs=4 xjbvs=1 jtss=1m njts=15",
        instance: "w=1u l=0.09u ad=1p pd=3u as=1p ps=3u",
        temp: 27.0,
        at: [1.0, 0.5, 0.0, -3.5],
        currents: [2.487729e-8, 0.0, 4.297455e-12, -2.488159e-8],
        charging: [6.734709e-16, 2.639840e-16, 2.639840e-16, 1.518106e-15, 9.373133e-16],
    },
    Reference {
        card: "nmos mtrlmod=1 eot=1.6n phig=4.2 epsrgate=0 easub=4.05",
        instance: "w=1u l=0.09u",
        temp: 27.0,
        at: [0.8, 0.9, 0.0, 0.0],
        currents: [1.579532e-4, 0.0, -1.579532e-4, -8.000000e-13],
        charging: [1.924048e-15, 7.134270e-16, 2.928031e-16, 7.408991e-16, 5.217855e-16],
    },
    Reference {
        card: "nmos vtl=1.5e5 xn=4 lambda=1n",
        instance: "w=1u l=0.06u",
        temp: 27.0,
        at: [0.8, 0.9, 0.0, 0.0],
        currents: [5.985668e-6, 0.0, -5.985667e-6, -8.000000e-13],
        charging: [8.755106e-16, 3.531556e-16, 2.882540e-16, 6.908304e-16, 5.166418e-16],
    },
    Reference {
        card: "nmos wpemod=1 kvth0we=0.02 k2we=0.01 ku0=-20n kvth0=5n kvsat=0.1",
        instance: "w=1u l=0.09u sa=0.3u sb=0.5u sca=4 scb=0.05 scc=0.001",
        temp: 27.0,
        at: [0.8, 0.6, 0.0, 0.0],
        currents: [7.754047e-9, 0.0, -7.753247e-9, -8.000000e-13],
        charging: [8.400953e-16, 2.753661e-16, 2.751038e-16, 8.264399e-16, 5.029682e-16],
    },
    Reference {
        card: "nmos geomod=2 rsh=10 dmcg=60n dmci=50n dwj=2n",
        instance: "w=4u l=0.09u nf=5 rgeomod=1 min=1",
        temp: 27.0,
        at: [0.8, 0.9, 0.0, 0.2],
        currents: [2.124923e-4, 0.0, -2.124923e-4, -3.456309e-13],
        charging: [6.629665e-15, 2.497566e-15, 1.148428e-15, 3.475183e-15, 2.178116e-15],
    },
    Reference {
        card: "nmos version=4.7",
        instance: "w=1u l=0.09u",
        temp: 27.0,
        at: [0.8, 0.6, 0.0, -0.2],
        currents: [2.701630e-8, 0.0, -2.701510e-8, -1.200000e-12],
        charging: [8.071440e-16, 2.758863e-16, 2.751007e-16, 7.659306e-16, 4.951806e-16],
    },
    Reference {
        card: "nmos version=4.6.5 igcmod=1",
        instance: "w=2u l=0.09u nf=2",
        temp: 27.0,
        at: [0.8, 0.9, 0.0, -0.2],
        currents: [3.030539e-5, 7.986728e-11, -3.030547e-5, -1.200000e-12],
        charging: [2.941107e-15, 1.121421e-15, 5.752601e-16, 1.363258e-15, 8.915657e-16],
    },
    Reference {
        card: "nmos version=4.5 igcmod=1 agidl=1e-9 bgidl=2e9",
        instance: "w=2u l=0.09u nf=2",
        temp: 80.0,
        at: [0.8, 0.9, 0.0, -0.2],
        currents: [4.100952e-5, 3.996900e-11, -4.100956e-5, -1.210000e-12],
        charging: [3.061047e-15, 1.166884e-15, 5.750143e-16, 1.360089e-15, 8.915323e-16],
    },
    Reference {
        card: "nmos diomod=1 jss=1u",
        instance: "w=1u l=0.09u ad=1p pd=3u as=1p ps=3u",
        temp: -55.0,
        at: [0.1, 0.5, 0.0, 0.75],
        currents: [1.009682e-6, 0.0, -1.012313e-6, 2.631423e-9],
        charging: [1.260932e-15, 3.458116e-16, 2.930429e-16, 4.360517e-15, 2.186972e-15],
    },
    Reference {
        card: "nmos diomod=2 bvs=6 xjbvs=1",
        instance: "w=1u l=0.09u ad=1p pd=3u as=1p ps=3u",
        temp: -55.0,
        at: [0.0, 0.5, 0.0, 0.8],
        currents: [-3.741019e-6, 0.0, -3.741019e-6, 7.482037e-6],
        charging: [1.425041e-15, 4.787230e-16, 4.100354e-16, 4.559184e-15, 2.555667e-15],
    },
    Reference {
        card: "nmos version=4.5 epsrox=3.12 mobmod=1",
        instance: "w=2u l=0.09u",
        temp: 27.0,
        at: [1.2, 0.9, 0.0, -0.2],
        currents: [4.233560e-5, 0.0, -4.233560e-5, -1.600000e-12],
        charging: [2.652476e-15, 1.001074e-15, 4.942688e-16, 1.378076e-15, 9.134711e-16],
    },
    Reference {
        card: "nmos version=4.5 permod=1 jss=1u jsws=1n jsd=1u jswd=1n",
        instance: "w=2u l=0.09u ad=1p as=1p pd=1u ps=1u",
        temp: 100.0,
        at: [0.5, 0.3, 0.0, 0.4],
        currents: [4.883328e-8, 0.0, -4.883358e-8, 3.000000e-13],
        charging: [1.993588e-15, 5.561377e-16, 5.535458e-16, 3.931946e-15, 1.987648e-15],
    },
    Reference {
        card: "nmos version=4.6.5 dmcg=5n dmci=2n dmcgt=10n jss=1m jsd=1m",
        instance: "w=2u l=0.09u",
        temp: 100.0,
        at: [0.5, 0.3, 0.0, 0.5],
        currents: [1.138998e-7, 0.0, -1.139003e-7, 5.000000e-13],
        charging: [2.105308e-15, 5.596757e-16, 5.535415e-16, 2.234030e-15, 1.103149e-15],
    },
];

/// Card, size, voltages, and the noise of the drain current in A²/Hz at 1 Hz
/// and at 10 GHz, by ngspice 47.
const NOISE: &[(&str, &str, [f64; 4], [f64; 2])] = &[
    ("nmos fnoimod=0 kf=1e-26", "w=2u l=0.09u", [1.0, 0.8, 0.0, 0.0], [1.615360e-15, 3.799765e-24]),
    (
        "nmos fnoimod=1 em=4e7",
        "w=2u l=0.09u nf=2",
        [1.0, 0.8, 0.0, 0.0],
        [1.858087e-17, 3.166842e-24],
    ),
    ("pmos fnoimod=1", "w=2u l=0.09u", [-0.1, -0.8, 0.0, 0.0], [2.112474e-19, 1.440548e-24]),
    (
        "nmos tnoimod=2 rnoia=0.6",
        "w=2u l=0.09u",
        [0.7, 0.8, 0.0, 0.0],
        [2.197831e-17, 3.286931e-24],
    ),
    ("nmos version=4.5", "w=2u l=0.09u", [0.7, 0.8, 0.0, 0.0], [2.197662e-17, 3.614650e-24]),
    (
        "nmos version=4.5 tnoimod=0 fnoimod=1",
        "w=4u l=0.06u nf=4",
        [1.0, 0.9, 0.0, 0.0],
        [5.008220e-17, 4.407755e-24],
    ),
];

#[test]
fn currents_and_capacitances_are_those_of_ngspice() {
    for reference in REFERENCES {
        let Reference { card: more, instance, temp, at, currents, charging } = reference;
        let options = format!(".temp {temp}\n.options gmin=1e-12");
        let transistor = Transistor::with(instance, &card(more), &options).unwrap();
        let what = format!("{more} {instance} at {at:?}");
        let (_, loads) = transistor.solve(*at);
        for (terminal, expected) in currents.iter().enumerate() {
            let what = format!("current {terminal} of {what}");
            assert_near(&what, loads.f[terminal + 1], *expected, 2e-6, 1e-14);
        }
        let [drain, gate, bulk] = [1, 2, 4].map(|driven| transistor.admittance(*at, driven, 1.0));
        let farads = [gate[1][1], -gate[0][1], -drain[1][1], bulk[3][1], drain[0][1]];
        for (pair, (value, expected)) in farads.iter().zip(charging).enumerate() {
            assert_near(&format!("capacitance {pair} of {what}"), *value, *expected, 1e-5, 1e-20);
        }
    }
}

#[test]
fn noise_is_that_of_ngspice() {
    for (more, instance, at, expected) in NOISE {
        let transistor = Transistor::load(instance, &card(more)).unwrap();
        let sources = transistor.noise(*at);
        for (hertz, expected) in [1.0, 1e10_f64].into_iter().zip(expected) {
            let at_drain =
                sources.iter().filter(|source| source.from.index() == 1 || source.to.index() == 1);
            let density: f64 = at_drain
                .map(|source| source.white + source.flicker / hertz.powf(source.exponent))
                .sum();
            assert_near(&format!("noise of {more} at {hertz} Hz"), density, *expected, 2e-6, 0.0);
        }
    }
}

#[test]
fn the_channel_induces_noise_in_the_gate() {
    // The noise of the gate current at 10 GHz in A²/Hz by ngspice 47.
    for (more, instance, at, expected) in [
        ("nmos tnoimod=2 rnoia=0.6", "w=2u l=0.09u", [0.7, 0.8, 0.0, 0.0], 6.682079e-26),
        (
            "nmos tnoimod=2 rnoib=0.7 tnoib=0.5 rnoic=0.3 tnoic=0.2",
            "w=2u l=0.09u nf=2",
            [-0.4, 0.6, 0.0, 0.0],
            8.781444e-26,
        ),
        ("nmos version=4.7 tnoimod=2", "w=2u l=0.09u", [0.05, 0.9, 0.0, 0.0], 5.359636e-26),
    ] {
        let sources = Transistor::load(instance, &card(more)).unwrap().noise(at);
        let density: f64 = sources
            .iter()
            .filter_map(|source| source.induced)
            .map(|induced| {
                let turn = std::f64::consts::TAU * 1e10 * induced.delay;
                induced.white * turn * turn / (1.0 + turn * turn)
            })
            .sum();
        assert_near(&format!("gate noise of {more}"), density, expected, 2e-6, 0.0);
    }
}

/// Every option once, so that each law takes part.
const OPTIONS: &[&str] = &[
    "nmos",
    "pmos",
    "nmos mobmod=1 capmod=0 xpart=0 rdsmod=1",
    "nmos mobmod=2 capmod=1 xpart=1 igcmod=1 igbmod=1",
    "nmos mobmod=3 capmod=0 xpart=1 igcmod=2 igbmod=1",
    "nmos mobmod=4 capmod=2 cvchargemod=1 xpart=0.5 rgatemod=1 rbodymod=1",
    "nmos mobmod=5 capmod=1 cvchargemod=1 rgatemod=2 xrcrg1=8",
    "nmos mobmod=6 rgatemod=3 rbodymod=2 rdsmod=1 rsw=300 rdw=200",
    "nmos agidl=1e-9 agisl=2e-9 bgidl=2e9 alpha0=1e-7 alpha1=0.5 beta0=15 rsh=20",
    "nmos gidlmod=1 agidl=1e-9 bgidl=2e9 rgidl=0.9 kgidl=0.1 fgidl=0.5",
    "nmos diomod=0 bvs=6 bvd=7 xjbvs=1 xjbvd=1",
    "nmos diomod=2 bvs=6 bvd=7 xjbvs=1 xjbvd=1 jtss=1m jtssws=1n jtsswgs=1n",
    "nmos mtrlmod=1 eot=1.6n phig=4.2 epsrgate=0",
    "nmos vtl=1.5e5 lambda=1n",
    "nmos dvtp2=1e-5 dvtp3=0.4 dvtp4=1 dvtp5=0.01 a1=0.05 a2=0.8",
    "nmos trnqsmod=1",
    "nmos trnqsmod=1 rgatemod=3 rbodymod=1 xpart=1",
    "nmos version=4.7 mobmod=2 igcmod=1 igbmod=1",
    "nmos version=4.6.5 mobmod=1 capmod=1 igcmod=1",
    "nmos version=4.5 mobmod=0 igcmod=1 igbmod=1 agidl=1e-9 bgidl=2e9",
];

#[test]
fn matrices_are_the_derivatives_of_currents_and_charges() {
    for more in OPTIONS {
        let transistor =
            Transistor::load("w=2u l=0.09u nf=2 ad=1p as=1p pd=3u ps=3u", &card(more)).unwrap();
        transistor.check(25);
    }
}

#[test]
fn everything_stays_finite_at_extreme_bias() {
    for more in OPTIONS {
        let transistor = Transistor::load("w=2u l=0.09u nf=2", &card(more)).unwrap();
        for case in (0..625).step_by(7) {
            let volts =
                |at: usize| [-10.0, -1.0, 0.0, 1.0, 10.0][case / 5_usize.pow(at as u32) % 5];
            let x: Vec<f64> = (0..transistor.size())
                .map(|at| if at == 0 { 0.0 } else { volts((at - 1) % 4) })
                .collect();
            let loads = transistor.at(&x);
            let matrices = loads.g.iter().chain(&loads.c).flatten();
            let mut all = matrices.chain(&loads.f).chain(&loads.q);
            assert!(all.all(|value| value.is_finite()), "{more} at {x:?}");
        }
    }
}

#[test]
fn source_and_drain_can_change_places() {
    // With equal junctions and overlaps, only the names of the ends differ.
    let same = "nmos cgdo=0.1n cgdl=50p cjd=1m rdw=70 aigd=0.012 igcmod=1 igbmod=1 pigcd=1 \
        rdsmod=1";
    let transistor = Transistor::load("w=2u l=0.09u", &card(same)).unwrap();
    let (_, forward) = transistor.solve([0.9, 0.8, 0.0, -0.1]);
    let (_, reverse) = transistor.solve([0.0, 0.8, 0.9, -0.1]);
    for (one, other) in [(1, 3), (2, 2), (3, 1), (4, 4)] {
        assert_near("current", reverse.f[other], forward.f[one], 1e-9, 1e-20);
        assert_near("charge", reverse.q[other], forward.q[one], 1e-9, 1e-26);
    }
}

#[test]
fn a_multiplier_is_like_transistors_in_parallel() {
    for more in ["nmos rgatemod=3 rbodymod=1 rdsmod=1 igcmod=1", "nmos trnqsmod=1"] {
        let [one, three] = ["m=1", "m=3"]
            .map(|m| Transistor::load(&format!("w=2u l=0.09u {m}"), &card(more)).unwrap());
        let at = [0.7, 0.9, 0.0, -0.2];
        let ((_, one), (_, three)) = (one.solve(at), three.solve(at));
        for terminal in 1..5 {
            assert_near("current", three.f[terminal], 3.0 * one.f[terminal], 1e-9, 1e-20);
            assert_near("charge", three.q[terminal], 3.0 * one.q[terminal], 1e-9, 1e-26);
        }
    }
}

#[test]
fn what_cannot_work_is_an_error() {
    for (more, expected) in [
        ("nmos mobmod=9", "`mobmod` = 9 is not supported"),
        ("nmos nsub=0", "`nsub` must be above zero"),
        ("nmos version=4.7 mobmod=4", "`mobmod` = 4 is not supported"),
    ] {
        let message = Transistor::load("w=1u l=0.1u", &card(more)).err();
        assert!(
            message.as_ref().is_some_and(|text| text.contains(expected)),
            "{more}: {message:?}"
        );
    }
}

#[test]
fn only_parameters_without_an_effect_give_a_warning() {
    let warnings = |more: &str| Transistor::warnings("w=1u l=0.1u", &card(more));
    let common = "nmos version=4.8.1 paramchk=1 binunit=1 tnom=27 lmin=0.05u lmax=1u wmin=0.1u \
        wmax=9u aigsd=0.012 vfb=-0.6 cf=0.1n tnoic=3";
    assert_eq!(warnings(common), Vec::<String>::new());
    for (more, expected) in [
        ("nmos zz=1", "`zz` has no effect"),
        ("nmos version=4.7 mult_i=1 ketac=0.1", "`ketac` has no effect"),
        ("nmos version=4.7 tvoffcv=0.1", "`tvoffcv` has no effect"),
        ("nmos ku0we=0.1", "`ku0we` has no effect"),
    ] {
        let found = warnings(more);
        assert!(found.iter().any(|text| text.contains(expected)), "{more}: {found:?}");
    }
}

#[test]
fn a_replaced_value_is_told() {
    let base = "nmos version=4.8 rgatemod=1 igcmod=1 wpemod=1 k1=0.4";
    let size = "w=1u l=0.1u as=1p ps=4u";
    let warnings =
        |size: &str, more: &str| Transistor::warnings(size, &card(&format!("{base} {more}")));
    assert_eq!(warnings(size, "ku0=0 kvsat=1 a2=1 mjs=0.99 njs=0.1 tnoia=0"), Vec::<String>::new());
    for (more, expected) in [
        ("a1=0.1 a2=1.5", "`a2` = 1.5 is above 1, so it is set to 1 and `a1` to 0"),
        ("a2=0", "`a2` = 0 for this size and temperature is too small, so it is set to 0.01"),
        ("njs=0.01", "`njs` = 0.01 is out of range, so it is set to 0.1"),
        ("mjswd=2", "`mjswd` = 2 is out of range, so it is set to 0.99"),
        ("pbs=-1", "`pbs` = -1 is out of range, so it is set to 0.1"),
        ("tpb=1 temp=127", "`pbs` = -99"),
        ("kvsat=5", "`kvsat` = 5 is out of range, so it is set to 1"),
        ("cjsws=-1", "`cjsws` = -1 is out of range, so it is set to 0"),
        ("tcj=-1 temp=127", "`cjs` is set to 0 at this temperature"),
        ("jss=-1", "`jss` = -1 is out of range"),
        ("rnoia=-3", "`rnoia` = -3 is out of range"),
        ("prwg=-1", "`prwg` = -1 for this size"),
        ("rdsw=-1", "`rdsw` = -1 for this size"),
        ("rdsmod=1 rswmin=-1", "`rswmin` = -1 for this size"),
        ("dlcig=-1n", "`dlcig` = -0.000000001 for this size"),
        ("ijthsrev=-1", "`ijthsrev` = -1 is out of range, so it is set to 0"),
        ("version=4.5 bvs=0", "`bvs` = 0 is out of range, so it is set to 10"),
        ("rshg=0", "`rgatemod` asks for a resistance of the gate"),
    ] {
        let (more, size) = match more.split_once(" temp=") {
            Some((more, degrees)) => (more, format!("{size} temp={degrees}")),
            None => (more, size.to_owned()),
        };
        let found = warnings(&size, more);
        assert!(found.iter().any(|text| text.contains(expected)), "{more}: {found:?}");
    }
    for (more, expected) in [
        ("sca=-1", "`sca` = -1 for this size"),
        ("sc=-1", "`sc` = -1 is negative, so it has no effect"),
        ("ps=0.5u", "`ps` is less than the edge at the gate"),
    ] {
        let found = warnings(&format!("w=1u l=0.1u {more}"), "");
        assert!(found.iter().any(|text| text.contains(expected)), "{more}: {found:?}");
    }
}

#[test]
fn the_number_of_fingers_has_a_limit() {
    // Each finger adds to the stress, so this one would never end.
    let around = "w=1u l=0.1u sa=1u sb=1u sd=1u";
    for count in ["1e16", "100001", "0.5"] {
        let message = Transistor::load(&format!("{around} nf={count}"), &card("nmos ")).err();
        assert!(message.is_some_and(|text| text.contains("must be from 1 to 100000")), "{count}");
    }
    let mut transistor = Transistor::load(&format!("{around} nf=2"), &card("nmos ")).unwrap();
    assert!(!transistor.can_set("nf", 1e16));
    assert!(transistor.can_set("nf", 4.0));
}

/// The parts of a current that a query has by name add up to that at the terminal.
#[test]
fn quantities_name_the_parts_of_a_current() {
    let query = |more: &str, at, name: &str| {
        let transistor = Transistor::load("w=1u l=0.1u", &format!("nmos level=54 {more}")).unwrap();
        transistor.query(at, name).unwrap()
    };
    // Without `dlcig` nothing flows where the gate lies over source and drain.
    let gate = "igcmod=1 igbmod=1";
    let at = [0.6, 1.2, 0.0, 0.0];
    assert_eq!(query(gate, at, "igs"), 0.0);
    assert_eq!(query(gate, at, "igd"), 0.0);
    assert_near("igcs", query(gate, at, "igcs"), 4.748_232_72e-18, 1e-6, 0.0);
    assert_near("igcd", query(gate, at, "igcd"), 5.854_102_38e-21, 1e-6, 0.0);
    // The channel names its ends by how they act, the diffusions do not.
    let ends = "igcmod=1 dlcig=10n dlcigd=20n toxe=1.5n";
    let (forward, reverse) = ([0.6, 1.2, 0.0, 0.0], [0.0, 1.2, 0.6, 0.0]);
    let swapped = "igcmod=1 dlcig=20n dlcigd=10n toxe=1.5n";
    for (one, other) in [("igcs", "igcs"), ("igcd", "igcd"), ("igs", "igd"), ("igd", "igs")] {
        let expected = query(ends, forward, one);
        assert!(expected > 0.0);
        assert_near(one, query(swapped, reverse, other), expected, 1e-9, 0.0);
    }
    // Impact ionisation is not tunnelling between the bands.
    let bulk = "alpha0=1e-8 alpha1=0.02 beta0=15 agidl=1n";
    let at = [1.5, 0.8, 0.0, 0.0];
    assert_eq!(query(bulk, at, "igidl"), 0.0);
    assert_near("isub", query(bulk, at, "isub"), 4.928_070_09e-10, 1e-6, 0.0);
}

/// In version 4.5 a breakdown factor of zero is one, except without a limit of
/// the current.
#[test]
fn a_breakdown_can_be_turned_off() {
    for (more, expected) in [
        ("version=4.5 diomod=0 xjbvs=0", 2.4005e-12),
        ("version=4.5 diomod=0 xjbvs=-1", 2.605_603_4e-9),
        ("version=4.5 diomod=2 xjbvs=0", 2.605_603_4e-9),
        ("version=4.8 diomod=2 xjbvs=0", 2.4005e-12),
    ] {
        let size = "w=5u l=0.5u ad=5p as=5p pd=10u ps=10u";
        let transistor = Transistor::load(size, &format!("nmos level=54 bvs=2 {more}")).unwrap();
        let (_, loads) = transistor.solve([0.0, 0.0, 0.0, -2.4]);
        assert_near(more, loads.f[3], expected, 1e-6, 0.0);
    }
}
