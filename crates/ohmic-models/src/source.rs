//! `V` and `I`: independent sources.

use std::f64::consts::TAU;
use std::sync::Arc;

use num_complex::Complex64;
use ohmic_base::{MatrixSlot, SimResult, Unknown};
use ohmic_device::{
    DeviceModel, ElementSpec, EvalContext, Layout, Port, PortSpec, SourceSpec, Stamps, Tunable,
    Waveform,
};

use crate::params::{Reader, above_zero, device_error, finite};
use crate::stamp::VoltageBranch;
use crate::tune::multiplier;
use crate::waveform;

/// What a source drives.
#[derive(Clone, Debug)]
enum Output {
    Voltage(VoltageBranch),
    /// A voltage behind the impedance of a port. The slot is the derivative of
    /// the branch equation by the current.
    Port(VoltageBranch, PortSpec, MatrixSlot),
    /// A voltage behind a resistance that a program sets, infinite for an open pin. The slot is
    /// that of `Port`.
    External(VoltageBranch, f64, MatrixSlot),
    /// Current from the first node through the source to the second.
    Current([Unknown; 2]),
}

/// An independent voltage or current source.
#[derive(Clone, Debug)]
pub(crate) struct Source {
    name: String,
    spec: SourceSpec,
    multiplier: f64,
    output: Output,
}

impl Source {
    /// Builds a voltage source.
    pub(crate) fn voltage(
        spec: &ElementSpec,
        ends: [Unknown; 2],
        source: &SourceSpec,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let is_external = matches!(source.waveform, Some(Waveform::External { .. }));
        let resistance = if is_external { reader.number(&["rser"])? } else { None };
        reader.finish(&[])?;
        let branch = VoltageBranch::new(layout, &spec.name, ends);
        let output = match source.port {
            None if is_external => {
                let resistance = series_resistance(&spec.name, resistance.unwrap_or(0.0))?;
                let diagonal = layout.entry(branch.current, branch.current);
                Output::External(branch, resistance, diagonal)
            }
            None => Output::Voltage(branch),
            Some(port) => {
                above_zero(&spec.name, "z0", port.impedance)?;
                let diagonal = layout.entry(branch.current, branch.current);
                Output::Port(branch, port, diagonal)
            }
        };
        Self::new(spec, source, 1.0, output)
    }

    /// Builds a current source.
    pub(crate) fn current(
        spec: &ElementSpec,
        ends: [Unknown; 2],
        source: &SourceSpec,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let multiplier = reader.positive(&["m"], 1.0)?;
        reader.finish(&[])?;
        Self::new(spec, source, multiplier, Output::Current(ends))
    }

    fn new(
        spec: &ElementSpec,
        source: &SourceSpec,
        multiplier: f64,
        output: Output,
    ) -> SimResult<Self> {
        let name = spec.name.clone();
        for value in [source.dc.unwrap_or(0.0), source.ac_magnitude.unwrap_or(0.0), source.ac_phase]
        {
            finite(&name, "a source value", value)?;
        }
        if let Some(waveform) = &source.waveform {
            waveform::check(waveform).map_err(|message| device_error(&name, message))?;
        }
        Ok(Self { name, spec: source.clone(), multiplier, output })
    }

    /// The DC value, which defaults to the start of the waveform.
    fn dc(&self) -> f64 {
        self.spec.dc.unwrap_or_else(|| self.at(0.0, 0.0))
    }

    fn ac_magnitude(&self) -> f64 {
        self.spec.ac_magnitude.unwrap_or(0.0)
    }

    /// The value at `time` in a transient analysis, where a modulated carrier has the signal of
    /// the time `slow`.
    fn at(&self, time: f64, slow: f64) -> f64 {
        match &self.spec.waveform {
            Some(waveform @ Waveform::Random { .. }) => {
                self.spec.dc.unwrap_or(0.0) + waveform::value(waveform, time)
            }
            Some(Waveform::External { points })
                if points.first().is_none_or(|(first, _)| time <= *first && *first > 0.0) =>
            {
                self.spec.dc.unwrap_or(0.0)
            }
            Some(waveform) => waveform::modulated(waveform, time, slow),
            None => self.spec.dc.unwrap_or(0.0),
        }
    }

    /// The value that applies in `cx`, with source ramping and multiplier.
    fn present(&self, cx: &EvalContext<'_>) -> f64 {
        let mut value = if cx.transient {
            self.at(cx.time, cx.slow_time.unwrap_or(cx.time))
        } else {
            self.dc()
        };
        if let (true, Output::Port(_, port, _)) = (cx.transient, &self.output)
            && port.power > 0.0
        {
            // As in ngspice, the voltage behind the impedance whose half has
            // this power as its peak in a matched load.
            let amplitude = (4.0 * port.power * port.impedance).sqrt();
            value += amplitude * (TAU * port.frequency * cx.time).cos();
        }
        value * cx.source_scale * self.multiplier
    }

    /// Adds a sinusoidal signal, given as magnitude and phase in degrees.
    fn excite(&self, [magnitude, phase]: [f64; 2], rhs: &mut [Complex64]) {
        let phasor = Complex64::from_polar(magnitude * self.multiplier, phase.to_radians());
        match &self.output {
            Output::Voltage(branch) | Output::Port(branch, ..) | Output::External(branch, ..) => {
                rhs[branch.current.index()] += phasor;
            }
            Output::Current([from, to]) => {
                rhs[from.index()] -= phasor;
                rhs[to.index()] += phasor;
            }
        }
    }
}

/// Checks the resistance of an `external` source, which may be infinite.
fn series_resistance(name: &str, value: f64) -> SimResult<f64> {
    if value >= 0.0 {
        return Ok(value);
    }
    Err(device_error(name, format!("`rser` = {value} cannot be negative")))
}

impl DeviceModel for Source {
    fn name(&self) -> &str {
        &self.name
    }

    fn is_linear(&self) -> bool {
        true
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let value = self.present(cx);
        match &self.output {
            Output::Voltage(branch) => {
                branch.stamp(cx, out);
                out.add_f(branch.current, -value);
            }
            Output::Port(branch, port, diagonal) => {
                branch.stamp(cx, out);
                out.add_f(branch.current, -value - port.impedance * cx.at(branch.current));
                out.add_g(*diagonal, -port.impedance);
            }
            // Without a connection the equation is `-1 ohm * i = 0`.
            Output::External(branch, resistance, diagonal) if resistance.is_infinite() => {
                let current = cx.at(branch.current);
                branch.stamp_current(cx, out);
                out.add_f(branch.current, -current);
                out.add_g(*diagonal, -1.0);
            }
            Output::External(branch, resistance, diagonal) => {
                branch.stamp(cx, out);
                out.add_f(branch.current, -value - resistance * cx.at(branch.current));
                out.add_g(*diagonal, -resistance);
            }
            Output::Current([from, to]) => {
                out.add_f(*from, value);
                out.add_f(*to, -value);
            }
        }
    }

    fn ac_excitation(&self, rhs: &mut [Complex64]) {
        self.excite([self.ac_magnitude(), self.spec.ac_phase], rhs);
    }

    fn distortion_excitation(&self, tone: usize, rhs: &mut [Complex64]) {
        if let Some(signal) = self.spec.distortion.get(tone).copied().flatten() {
            self.excite(signal, rhs);
        }
    }

    fn next_breakpoint(&self, time: f64) -> Option<f64> {
        waveform::next_corner(self.spec.waveform.as_ref()?, time)
    }

    fn drive(&mut self, points: &Arc<[(f64, f64)]>) -> bool {
        let Some(Waveform::External { points: own }) = &mut self.spec.waveform else {
            return false;
        };
        *own = Arc::clone(points);
        true
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        if let (Output::External(_, resistance, _), "rser") = (&mut self.output, name) {
            *resistance = series_resistance(&self.name, value)?;
            return Ok(true);
        }
        let value = finite(&self.name, name, value)?;
        if let (Output::Port(_, port, _), "z0") = (&mut self.output, name) {
            port.impedance = above_zero(&self.name, name, value)?;
            return Ok(true);
        }
        match name {
            "dc" => self.spec.dc = Some(value),
            "acmag" => self.spec.ac_magnitude = Some(value),
            "acphase" => self.spec.ac_phase = value,
            "m" if matches!(self.output, Output::Current(_)) => {
                self.multiplier = above_zero(&self.name, name, value)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        let mut list = vec![Tunable::new("dc", self.dc()).principal()];
        // The phase of a source without a magnitude is only its default.
        if self.ac_magnitude() != 0.0 {
            list.push(Tunable::new("acmag", self.ac_magnitude()).reactive());
            list.push(Tunable::new("acphase", self.spec.ac_phase).reactive());
        }
        match &self.output {
            Output::Voltage(_) => {}
            Output::External(_, resistance, _)
                if *resistance == 0.0 || resistance.is_infinite() => {}
            Output::External(_, resistance, _) => list.push(Tunable::new("rser", *resistance)),
            Output::Port(_, port, _) => list.push(Tunable::new("z0", port.impedance)),
            Output::Current(_) => list.extend(multiplier(self.multiplier)),
        }
        list
    }

    fn signal_branch(&self) -> Option<Unknown> {
        self.spec.ac_magnitude?;
        match &self.output {
            Output::Voltage(branch) | Output::Port(branch, ..) | Output::External(branch, ..) => {
                Some(branch.current)
            }
            Output::Current(_) => None,
        }
    }

    fn port(&self) -> Option<Port> {
        let Output::Port(branch, port, _) = &self.output else { return None };
        Some(Port {
            name: self.name.clone(),
            number: port.number,
            impedance: port.impedance,
            branch: branch.current,
        })
    }

    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let (voltage, current) = match &self.output {
            Output::Voltage(branch) | Output::Port(branch, ..) | Output::External(branch, ..) => {
                (branch.voltage(cx), cx.at(branch.current))
            }
            Output::Current([from, to]) => (cx.across(*from, *to), self.present(cx)),
        };
        match name {
            "dc" => Some(self.dc()),
            "acmag" => Some(self.ac_magnitude()),
            "acphase" => Some(self.spec.ac_phase),
            "v" => Some(voltage),
            "i" | "current" => Some(current),
            "p" => Some(voltage * current),
            "portnum" => self.port().map(|port| f64::from(port.number)),
            "rser" => match &self.output {
                Output::External(_, resistance, _) => Some(*resistance),
                _ => None,
            },
            "z0" => self.port().map(|port| port.impedance),
            _ => None,
        }
    }
}
