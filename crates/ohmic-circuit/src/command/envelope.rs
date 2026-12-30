//! `.env`: harmonic balance whose amplitudes change slowly.

use std::sync::Arc;

use ohmic_base::Unknown;
use ohmic_device::{
    BalanceRequest, Channel, ElementKind, EnvelopeOutput, EnvelopeRequest, Modulation, PulseFilter,
    Reference, Tone, Waveform, Window,
};
use ohmic_syntax::{Arg, Command, Key, Value, Word};

use super::periodic::ITERATIONS;
use crate::args::Flat;
use crate::code;
use crate::elaborate::Elaborator;
use crate::scope::ScopeId;

const USAGE: &str = "tones=f1 [f2] nharms=n1 [n2] env_step=time env_stop=time [intmodmax=order] \
                     [points=...] [iterations=...] [harmonic=...] [harmonic2=...] [from=time] \
                     [window=hann|rect] [out=node or out=(node,reference)] [load=ohms] \
                     [channel=width] [spacing=distance] [signal=source] [ref=node rate=...]";

/// The resistance that turns a voltage into a power unless given.
const LOAD: f64 = 50.0;

/// Settings that only make sense together with others, until all are read.
#[derive(Default)]
struct Loose<'a> {
    points: Option<(u32, &'a Value)>,
    frequencies: Vec<f64>,
    harmonics: Vec<u32>,
    order: Option<u32>,
    /// The settings that need `out`: whether one of them is there.
    needs_output: bool,
    output: Option<[Unknown; 2]>,
    load: Option<f64>,
    width: Option<f64>,
    spacing: Option<f64>,
    signal: Option<&'a Word>,
    reference: Option<[Unknown; 2]>,
    rate: Option<f64>,
}

impl Elaborator {
    /// `.env tones=f1 nharms=n1 env_step=dt env_stop=t`, with the names of HSPICE, and more settings
    /// of this program.
    pub(super) fn envelope(
        &mut self,
        scope: ScopeId,
        command: &Command,
    ) -> Option<EnvelopeRequest> {
        let lists = self.envelope_lists(command)?;
        let mut request = EnvelopeRequest {
            steady: BalanceRequest {
                tones: Vec::new(),
                order: 0,
                points: None,
                iterations: ITERATIONS,
                oscillator: None,
            },
            step: 0.0,
            stop: 0.0,
            product: [1, 0],
            from: 0.0,
            window: Window::default(),
            output: None,
        };
        let mut loose = Loose::default();
        for (key, values) in &lists {
            let setting = (key.name.text.as_str(), values.as_slice());
            self.envelope_setting(scope, command, setting, (&mut request, &mut loose))?;
        }
        if request.step == 0.0 || request.stop == 0.0 {
            return self.bad_envelope(command);
        }
        self.envelope_tones(command, &loose, &mut request)?;
        request.output = self.envelope_output(command, &loose)?;
        self.check_envelope(command, &request)?;
        Some(request)
    }

    /// The settings with their values. Those of `tones` and `nharms` may stand apart, as in
    /// `tones=1g 0.9g`.
    fn envelope_lists<'a>(&mut self, command: &'a Command) -> Option<Vec<(&'a Key, Vec<Value>)>> {
        let mut lists: Vec<(&Key, Vec<Value>)> = Vec::new();
        for arg in &command.args {
            match arg {
                Arg::Assign(key, values) => {
                    if lists.iter().any(|(earlier, _)| earlier.name.text == key.name.text) {
                        return self.given_twice(&key.name.text, key.name.span);
                    }
                    lists.push((key, values.clone()));
                }
                Arg::Value(value) => match lists.last_mut() {
                    Some((key, values)) if matches!(&*key.name.text, "tones" | "nharms") => {
                        values.push(value.clone());
                    }
                    _ => return self.bad_envelope(command),
                },
                _ => return self.bad_envelope(command),
            }
        }
        Some(lists)
    }

    /// The step and the end of an `.env`.
    pub(super) fn envelope_times(
        &mut self,
        scope: ScopeId,
        command: &Command,
    ) -> Option<(f64, f64)> {
        let flat = Flat::new(&command.args);
        let mut time = |wanted: &str| {
            let is_wanted = |(key, _): &&(&Key, &[Value])| key.name.text == wanted;
            match flat.assigned.iter().find(is_wanted) {
                Some((_, [value])) => self.above_zero(scope, value, "the time"),
                _ => None,
            }
        };
        Some((time("env_step")?, time("env_stop")?))
    }

    fn envelope_setting<'a>(
        &mut self,
        scope: ScopeId,
        command: &Command,
        (name, values): (&str, &'a [Value]),
        (request, loose): (&mut EnvelopeRequest, &mut Loose<'a>),
    ) -> Option<()> {
        match (name, values) {
            ("tones", _) => {
                for value in values {
                    loose.frequencies.push(self.above_zero(scope, value, "the frequency")?);
                }
            }
            ("nharms", _) => {
                for value in values {
                    let count = self.count(scope, value, "the number of harmonics", 1)?;
                    loose.harmonics.push(count);
                }
            }
            ("intmodmax", [value]) => {
                loose.order = Some(self.count(scope, value, "the order", 1)?);
            }
            ("env_step", [value]) => {
                request.step = self.above_zero(scope, value, "the time step")?;
            }
            ("env_stop", [value]) => {
                request.stop = self.above_zero(scope, value, "the end")?;
            }
            ("points", [value]) => {
                loose.points = Some((self.count(scope, value, "the number of points", 1)?, value));
            }
            ("iterations", [value]) => {
                request.steady.iterations =
                    self.count(scope, value, "the number of iterations", 1)?;
            }
            ("harmonic", [value]) => request.product[0] = self.signed_harmonic(scope, value)?,
            ("harmonic2", [value]) => request.product[1] = self.signed_harmonic(scope, value)?,
            ("from", [value]) => request.from = self.settling_time(scope, value)?,
            ("window", [Value::Word(word)]) if word.text == "hann" => {
                request.window = Window::Hann;
            }
            ("window", [Value::Word(word)]) if word.text == "rect" => {
                request.window = Window::Rectangular;
            }
            ("out", [..]) => loose.output = Some(self.voltage_between(scope, command, values)?),
            _ => {
                loose.needs_output = true;
                match (name, values) {
                    ("load", [value]) => {
                        loose.load = Some(self.above_zero(scope, value, "the load")?);
                    }
                    ("channel", [value]) => {
                        loose.width = Some(self.above_zero(scope, value, "the channel")?);
                    }
                    ("spacing", [value]) => {
                        loose.spacing = Some(self.above_zero(scope, value, "the spacing")?);
                    }
                    ("rate", [value]) => {
                        loose.rate = Some(self.above_zero(scope, value, "the rate")?);
                    }
                    ("signal", [Value::Word(word)]) => loose.signal = Some(word),
                    ("ref", [..]) => {
                        loose.reference = Some(self.voltage_between(scope, command, values)?);
                    }
                    _ => return self.bad_envelope(command),
                }
            }
        }
        Some(())
    }

    fn voltage_between(
        &mut self,
        scope: ScopeId,
        command: &Command,
        values: &[Value],
    ) -> Option<[Unknown; 2]> {
        let mut nodes = [Unknown::GROUND; 2];
        if values.is_empty() || values.len() > 2 {
            return self.bad_envelope(command);
        }
        for (node, value) in nodes.iter_mut().zip(values) {
            let Value::Word(word) = value else { return self.bad_envelope(command) };
            *node = self.output_node(scope, &word.text, word.span)?;
        }
        Some(nodes)
    }

    fn envelope_tones(
        &mut self,
        command: &Command,
        loose: &Loose<'_>,
        request: &mut EnvelopeRequest,
    ) -> Option<()> {
        let Loose { frequencies, harmonics, .. } = loose;
        let is_plain = frequencies.len() == 1 && loose.order.is_none() && request.product[1] == 0;
        if !(1..=2).contains(&frequencies.len())
            || frequencies.len() != harmonics.len()
            || frequencies.len() == 1 && !is_plain
        {
            return self.bad_envelope(command);
        }
        let highest = harmonics.iter().copied().fold(1, u32::max);
        let steady = &mut request.steady;
        steady.tones = frequencies
            .iter()
            .zip(harmonics)
            .map(|(&frequency, &harmonics)| Tone { frequency, harmonics })
            .collect();
        steady.order = loose.order.unwrap_or(highest);
        steady.points = loose.points.map(|(points, at)| self.enough_points(points, highest, at));
        self.check_products_of(command, &request.steady, &[request.product])?;
        self.check_above_zero(command, &request.steady, request.product)
    }

    /// The output with its channel and what the signal should be. The only `vmrf` source is the
    /// signal unless the statement says something else.
    #[allow(clippy::option_option, reason = "the outer level is an error that was reported")]
    fn envelope_output(
        &mut self,
        command: &Command,
        loose: &Loose<'_>,
    ) -> Option<Option<EnvelopeOutput>> {
        let Some(nodes) = loose.output else {
            if !loose.needs_output {
                return Some(None);
            }
            let message = "`load`, `channel`, `spacing`, `signal`, `ref` and `rate` need the voltage \
                           `out`";
            return self.wrong_envelope(command, message);
        };
        let source = match loose.signal {
            Some(word) => {
                let found = self.modulation(&word.text);
                if found.is_none() && !self.incomplete {
                    let message = format!("`{}` is not a source with `vmrf`", word.text);
                    self.scopes.error(code::BAD_REFERENCE, message, word.span);
                    return None;
                }
                found
            }
            None => self.only_modulation(),
        };
        let reference = match (loose.reference, loose.rate) {
            (Some(_), _) if loose.signal.is_some() => {
                return self.wrong_envelope(command, "`signal` and `ref` do not go together");
            }
            (Some(nodes), Some(rate)) => Some(Reference::Voltage { nodes, symbol: 1.0 / rate }),
            (None, None) => source.clone().map(Reference::Source),
            _ => {
                let message = "`ref`, the voltage without errors, and `rate`, the symbols for each \
                               second, go together";
                return self.wrong_envelope(command, message);
            }
        };
        let width = loose.width.or_else(|| source.as_deref().map(bandwidth));
        let spacing = loose.spacing.or(width);
        let channel = width.zip(spacing).map(|(width, spacing)| Channel { width, spacing });
        if channel.is_none() && loose.spacing.is_some() {
            return self.wrong_envelope(command, "`spacing` needs the width of the `channel`");
        }
        Some(Some(EnvelopeOutput { nodes, load: loose.load.unwrap_or(LOAD), channel, reference }))
    }

    fn check_envelope(&mut self, command: &Command, request: &EnvelopeRequest) -> Option<()> {
        let EnvelopeRequest { step, stop, from, output, .. } = request;
        let slowest = request.steady.tones.iter().map(|tone| tone.frequency);
        let slowest = slowest.fold(f64::INFINITY, f64::min);
        let channel = output.as_ref().and_then(|output| output.channel);
        let reach = channel.map_or(0.0, |channel| channel.spacing + 0.5 * channel.width);
        let message = if stop < step {
            "`env_stop` comes before the first `env_step`".to_owned()
        } else if *from > stop - 2.0 * step {
            "`from` leaves less than two steps for the spectrum".to_owned()
        } else if step * slowest < 1.0 {
            "`env_step` is shorter than a period of the carrier; use `.tran`".to_owned()
        } else if 2.0 * reach * step > 1.0 {
            format!(
                "the neighbouring channels reach {reach} Hz from the carrier, but a spectrum with \
                 this `env_step` ends at {} Hz; make `env_step` {:.3e} or shorter",
                0.5 / step,
                0.5 / reach
            )
        } else {
            return Some(());
        };
        self.wrong_envelope(command, &message)
    }

    /// The signal of a source with `vmrf`.
    fn modulation(&self, name: &str) -> Option<Arc<Modulation>> {
        self.modulations().find(|(own, _)| *own == name).map(|(_, modulation)| modulation)
    }

    fn only_modulation(&self) -> Option<Arc<Modulation>> {
        let mut all = self.modulations();
        let first = all.next()?;
        all.next().is_none().then_some(first.1)
    }

    /// All sources with `vmrf` and their signals.
    pub(super) fn modulations(&self) -> impl Iterator<Item = (&str, Arc<Modulation>)> {
        self.drafts.iter().filter_map(|draft| match &draft.spec.kind {
            ElementKind::VoltageSource(source) | ElementKind::CurrentSource(source) => {
                match &source.waveform {
                    Some(Waveform::Modulated(modulation)) => {
                        Some((draft.spec.name.as_str(), Arc::clone(modulation)))
                    }
                    _ => None,
                }
            }
            _ => None,
        })
    }

    fn wrong_envelope<T>(&mut self, command: &Command, message: &str) -> Option<T> {
        self.scopes.error(code::BAD_VALUE, message, command.name.span);
        None
    }

    fn bad_envelope<T>(&mut self, command: &Command) -> Option<T> {
        self.bad_command(command, USAGE)?;
        None
    }
}

/// The width of the spectrum of a signal, or for a filter without an end the rate of its symbols.
fn bandwidth(modulation: &Modulation) -> f64 {
    let excess = match modulation.filter {
        PulseFilter::Cosine(share) | PulseFilter::RootCosine(share) => share,
        PulseFilter::Hold | PulseFilter::Gauss(_) => 0.0,
    };
    (1.0 + excess) / modulation.symbol
}
