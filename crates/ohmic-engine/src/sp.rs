//! Scattering parameters: `.sp`.
//!
//! A port is a voltage source with an impedance `z` in series, so exciting one
//! of them while the others are quiet is the measurement that defines a column
//! of S. With one volt behind port `j` and the current `i_k` that then flows
//! into the source of port `k`,
//!
//! `S_kj = sqrt(z_j / z_k) (delta_kj + 2 z_k i_k)`.

use num_complex::Complex64;
use ohmic_base::{SimError, SimResult};
use ohmic_device::{Circuit, FrequencySweep, NoiseSource, Port};
use ohmic_linalg::dense::DenseLu;
use ohmic_linalg::{Pattern, SparseLu};
use ohmic_results::{Quantity, Run, TableInfo, Variable};

use crate::ac::Linearised;
use crate::frequency;
use crate::noise::induced_transfer;
use crate::output::{self, RowWriter};

/// Boltzmann constant in joules per kelvin, exact by definition.
const BOLTZMANN: f64 = 1.380_649e-23;
/// A matrix of ports with pivots further apart than this has no inverse.
const LEAST_PIVOT: f64 = 1e-12;

/// Runs `.sp`.
pub(crate) fn run(
    circuit: &Circuit,
    sweep: &FrequencySweep,
    noise: bool,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let frequencies = frequency::points(sweep, true)?;
    let ports = ports(circuit)?;
    let mut linearised = Linearised::new(circuit, run.observer, run.cancel)?;
    let mut generators = Vec::new();
    if noise {
        let cx = linearised.conditions.at(&linearised.solution, false);
        circuit.batches.iter().for_each(|batch| batch.noise(&cx, &mut generators));
    }
    let thermal = 4.0 * BOLTZMANN * circuit.options.temperature;

    run.sink.begin(&TableInfo {
        analysis: "sp",
        title: circuit.title.clone(),
        complex: true,
        variables: columns(&ports, noise),
    })?;
    let unknowns = circuit.topology.unknowns.len();
    let mut writer = RowWriter::default();
    for (index, &frequency) in frequencies.iter().enumerate() {
        run.cancel.check()?;
        let solver = linearised.factor(frequency)?;
        let measured = Measured::new(solver, &ports, unknowns);
        let mut row = measured.row(&ports);
        if noise {
            let currents = PortNoise::new(solver, &ports, unknowns);
            let correlation = currents.correlation(&generators, &ports, &measured, frequency);
            row.extend(&correlation.0);
            if ports.len() == 2 {
                let y = &measured.admittance;
                let figures = NoiseFigures::new(&correlation, y, thermal, ports[0].impedance);
                row.extend(figures.0);
            }
        }
        writer.complex(run, frequency, &row)?;
        writer.progress(run, (index + 1) as f64 / frequencies.len() as f64);
    }
    run.sink.end()
}

/// The ports in order. They must be numbered from 1 without gaps.
fn ports(circuit: &Circuit) -> SimResult<Vec<Port>> {
    let mut ports: Vec<Port> = circuit.batches.iter().flat_map(|batch| batch.ports()).collect();
    ports.sort_by_key(|port| port.number);
    if ports.is_empty() {
        return Err(SimError::Request(
            "`.sp` needs ports: voltage sources with `portnum 1`, `portnum 2` and so on".to_owned(),
        ));
    }
    for (expected, port) in (1..).zip(&ports) {
        if port.number < expected {
            let message =
                format!("port {} occurs twice; the second is `{}`", port.number, port.name);
            return Err(SimError::Request(message));
        }
        if port.number > expected {
            let message =
                format!("there is no port {expected}, but `{}` is port {}", port.name, port.number);
            return Err(SimError::Request(message));
        }
    }
    Ok(ports)
}

fn columns(ports: &[Port], noise: bool) -> Vec<Variable> {
    let column = |name: String| output::scale(&name, Quantity::Other);
    let count = ports.len();
    let matrix = |letter: &'static str| {
        (0..count * count)
            .map(move |cell| column(format!("{letter}_{}_{}", cell / count + 1, cell % count + 1)))
    };
    let mut list = vec![output::scale("frequency", Quantity::Frequency)];
    list.extend(matrix("s").chain(matrix("y")).chain(matrix("z")));
    list.push(column("rbase".to_owned()));
    // One reference is enough unless the ports differ.
    list.extend(others(ports).map(|port| column(format!("z0_{}", port.number))));
    if noise {
        list.extend(matrix("cy"));
        if count == 2 {
            list.extend(["nf", "sopt", "nfmin", "rn"].map(|name| column(name.to_owned())));
        }
    }
    list
}

/// Ports whose reference impedance is not that of port 1.
fn others(ports: &[Port]) -> impl Iterator<Item = &Port> {
    ports.iter().filter(|port| port.impedance != ports[0].impedance)
}

/// A square matrix with one row and column per port, stored by row.
#[derive(Clone, Debug)]
struct Matrix(Vec<Complex64>);

impl Matrix {
    fn from_fn(size: usize, mut cell: impl FnMut(usize, usize) -> Complex64) -> Self {
        Self((0..size * size).map(|index| cell(index / size, index % size)).collect())
    }

    /// `self * other^-1`, or NaN everywhere when there is no inverse.
    fn over(&self, other: &Self, size: usize) -> Self {
        // X B = A is solved by columns as B^T X^T = A^T.
        let pairs: Vec<_> = (0..size * size).map(|index| (index / size, index % size)).collect();
        let solve = || {
            let (pattern, _) = Pattern::from_pairs(size, &pairs).ok()?;
            let lu = DenseLu::new(&pattern, &other.0).ok()?;
            if lu.pivot_ratio() < LEAST_PIVOT {
                return None;
            }
            let rows: Option<Vec<_>> = self.0.chunks(size).map(|row| lu.solve(row).ok()).collect();
            Some(Self(rows?.concat()))
        };
        solve().unwrap_or_else(|| Self::from_fn(size, |_, _| f64::NAN.into()))
    }
}

/// The responses of the ports at one frequency.
struct Measured {
    /// Column `j` belongs to one volt behind port `j`.
    scattering: Matrix,
    admittance: Matrix,
    impedance: Matrix,
}

impl Measured {
    fn new(solver: &mut dyn SparseLu<Complex64>, ports: &[Port], unknowns: usize) -> Self {
        let responses: Vec<Vec<Complex64>> = ports
            .iter()
            .map(|port| {
                let mut response = vec![Complex64::ZERO; unknowns];
                response[port.branch.index()] = 1.0.into();
                solver.solve(&mut response[1..]);
                response
            })
            .collect();
        let count = ports.len();
        // The branch current flows out of the circuit into the source.
        let outward = |port: usize, excited: usize| responses[excited][ports[port].branch.index()];
        let unit = |a: usize, b: usize| if a == b { 1.0 } else { 0.0 };
        let voltages = Matrix::from_fn(count, |port, excited| {
            outward(port, excited) * ports[port].impedance + unit(port, excited)
        });
        let currents = Matrix::from_fn(count, |port, excited| -outward(port, excited));
        Self {
            scattering: Matrix::from_fn(count, |port, excited| {
                let z = ports[port].impedance;
                let wave = outward(port, excited) * 2.0 * z + unit(port, excited);
                wave * (ports[excited].impedance / z).sqrt()
            }),
            admittance: currents.over(&voltages, count),
            impedance: voltages.over(&currents, count),
        }
    }

    fn row(&self, ports: &[Port]) -> Vec<Complex64> {
        let mut row = [&self.scattering, &self.admittance, &self.impedance]
            .into_iter()
            .flat_map(|matrix| matrix.0.iter().copied())
            .collect::<Vec<_>>();
        row.push(ports[0].impedance.into());
        row.extend(others(ports).map(|port| Complex64::from(port.impedance)));
        row
    }
}

/// The transfer from every node to the current of each port.
struct PortNoise(Vec<Vec<Complex64>>);

impl PortNoise {
    fn new(solver: &mut dyn SparseLu<Complex64>, ports: &[Port], unknowns: usize) -> Self {
        let adjoint = |port: &Port| {
            let mut adjoint = vec![Complex64::ZERO; unknowns];
            adjoint[port.branch.index()] = 1.0.into();
            solver.solve_transpose(&mut adjoint[1..]);
            adjoint[0] = Complex64::ZERO;
            adjoint
        };
        Self(ports.iter().map(adjoint).collect())
    }

    /// The correlation `<i_a i_b*>` in A²/Hz of the noise currents into the
    /// ports while all of them are shorted.
    ///
    /// The adjoint gives the currents with the port impedances in place. The
    /// voltage `z i` this leaves across a port is taken out with Y.
    fn correlation(
        &self,
        generators: &[NoiseSource],
        ports: &[Port],
        measured: &Measured,
        frequency: f64,
    ) -> Matrix {
        let count = ports.len();
        let mut sum = Matrix::from_fn(count, |_, _| Complex64::ZERO);
        for generator in generators {
            let mut density = generator.white;
            if generator.flicker != 0.0 {
                density += generator.flicker / frequency.powf(generator.exponent);
            }
            // With an induced current the density is part of the transfer.
            let root = density.sqrt();
            let loaded = self.0.iter().map(|adjoint| {
                let transfer = adjoint[generator.to.index()] - adjoint[generator.from.index()];
                match induced_transfer(generator, adjoint, frequency) {
                    Some(induced) => transfer * root + induced,
                    None => transfer,
                }
            });
            let loaded: Vec<Complex64> = loaded.collect();
            let density = if generator.induced.is_some() { 1.0 } else { density };
            let shorted: Vec<Complex64> = (0..count)
                .map(|a| {
                    let taken = (0..count).map(|b| {
                        measured.admittance.0[a * count + b] * ports[b].impedance * loaded[b]
                    });
                    -loaded[a] - taken.sum::<Complex64>()
                })
                .collect();
            for (index, cell) in sum.0.iter_mut().enumerate() {
                *cell += shorted[index / count] * shorted[index % count].conj() * density;
            }
        }
        sum
    }
}

/// Noise figure in dB, best source reflection, lowest noise figure in dB and
/// noise resistance of a two-port.
struct NoiseFigures([Complex64; 4]);

impl NoiseFigures {
    /// `thermal` is `4 k T`.
    fn new(correlation: &Matrix, admittance: &Matrix, thermal: f64, impedance: f64) -> Self {
        let [c11, c12, _, c22] = correlation.0[..] else { return Self([f64::NAN.into(); 4]) };
        let [y11, _, y21, _] = admittance.0[..] else { return Self([f64::NAN.into(); 4]) };
        // The same noise as a voltage and a current source at the input:
        // v = -i2 / y21 and i = i1 - i2 y11 / y21.
        let ratio = y11 / y21;
        let voltage = c22.re / y21.norm_sqr();
        let current = c11.re + ratio.norm_sqr() * c22.re - 2.0 * (c12 * ratio.conj()).re;
        // <i v*>, which is the voltage density times the correlation admittance.
        let cross = -(c12 - ratio * c22) / y21.conj();
        // The best source admittance. Without voltage noise it is infinite.
        let susceptance = -cross.im / voltage;
        let conductance = (current / voltage - susceptance * susceptance).max(0.0).sqrt();
        let resistance = voltage / thermal;
        let lowest = 1.0 + 2.0 * (cross.re + voltage * conductance) / thermal;
        let best = Complex64::new(conductance, susceptance);
        let source = Complex64::from(1.0 / impedance);
        let factor = lowest + resistance * impedance * (source - best).norm_sqr();
        let decibel = |factor: f64| Complex64::from(10.0 * factor.log10());
        let reflection = (source - best) / (source + best);
        Self([decibel(factor), reflection, decibel(lowest), resistance.into()])
    }
}
