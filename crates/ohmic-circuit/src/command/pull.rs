//! `.loadpull`: harmonic balance for many reflection coefficients at a port.

use std::sync::Arc;

use ohmic_base::{Diagnostic, Span};
use ohmic_device::{
    Chart, ElementKind, Places, PullRequest, PulledPort, Reflection, SecondTone, SourceSpec,
    Spread, Tuning, Waveform,
};
use ohmic_syntax::{Command, Value, Word};

use super::periodic::ITERATIONS;
use crate::args::{Flat, Positional};
use crate::code;
use crate::elaborate::Elaborator;
use crate::scope::ScopeId;

const USAGE: &str = "load [source] polar|rect points start stop points start stop fund=frequency \
                     [f2=frequency] [level2=decibels] [harmonics2=...] [order=...] \
                     [pull=load|source] [harmonics=...] [points=...] [iterations=...] \
                     [gamma2=(magnitude,degrees)] ... [gammah=(magnitude,degrees)] \
                     [gamma0=(magnitude,degrees)] [tuner=file] [other=(magnitude,degrees)] \
                     [supply=(source,...)] [search=...]; or load [source] files=(file,...) \
                     with the same settings";

/// The highest harmonic unless given.
const HARMONICS: u32 = 10;
/// The last step of the search for an optimum unless given.
const SEARCH: f64 = 1e-3;
/// Most points of a grid. Each one is a steady state of its own.
const MOST_POINTS: u32 = 10_000;
/// How far below 1 the reflection coefficient of a source has to be.
const ROUNDING: f64 = 1e-9;
/// Most sources that a warning names.
const MOST_NAMED: usize = 5;
/// The lowest order with the products `2 f1 - f2` and `2 f2 - f1`.
const THIRD_ORDER: u32 = 3;
/// The largest difference of two tones in decibels.
const MOST_LEVEL: f64 = 200.0;

/// Settings that only make sense together with others, until all are read.
#[derive(Default)]
struct Loose<'a> {
    points: Option<(u32, &'a Value)>,
    /// The second tone: frequency, harmonics, order and level in decibels.
    second: Option<f64>,
    harmonics: Option<u32>,
    order: Option<u32>,
    level: Option<f64>,
    tuner: Option<&'a Value>,
    files: Vec<&'a Value>,
}

impl Elaborator {
    /// `.loadpull load [source] polar magnitudes start stop phases start stop`,
    /// or the same with `rect` for real and imaginary part, or no grid but `files`, then
    /// settings by name.
    pub(super) fn load_pull(&mut self, scope: ScopeId, command: &Command) -> Option<PullRequest> {
        let mut flat = Flat::new(&command.args);
        let (ports, chart) = self.pull_ports(command, &mut flat)?;
        let places = match chart {
            Some(chart) => Places::Grid {
                chart,
                first: self.spread(scope, &mut flat.positional)?,
                second: self.spread(scope, &mut flat.positional)?,
            },
            None => Places::Measured(Vec::new()),
        };
        let mut names = ports.into_iter().map(|port| port.text);
        let mut request = PullRequest {
            load: names.next()?,
            source: names.next(),
            pulled: PulledPort::Load,
            places,
            frequency: 0.0,
            harmonics: HARMONICS,
            second: None,
            points: None,
            iterations: ITERATIONS,
            at_harmonics: Vec::new(),
            beyond: Reflection::default(),
            at_difference: Reflection::default(),
            tuner: None,
            other: Reflection::default(),
            supplies: Vec::new(),
            search: SEARCH,
        };
        let loose = self.pull_settings(scope, command, &flat, &mut request)?;
        self.second_tone(command, &loose, &mut request)?;
        if let Some((points, value)) = loose.points {
            let highest = request.second.map_or(0, |second| second.harmonics);
            let highest = request.harmonics.max(highest);
            request.points = Some(self.enough_points(points, highest, value));
        }
        self.tuner_files(command, &loose, &mut request)?;
        self.check_pull(command, &request)?;
        if request.supplies.is_empty() {
            request.supplies = self.supplies();
        }
        if !request.supplies.is_empty() {
            self.check_other_supplies(command);
        }
        Some(request)
    }

    /// The load, the source if there is one, and how the grid is given, if it is.
    fn pull_ports(
        &mut self,
        command: &Command,
        flat: &mut Flat<'_>,
    ) -> Option<(Vec<Word>, Option<Chart>)> {
        let mut ports: Vec<Word> = Vec::new();
        let chart = loop {
            match flat.positional.next() {
                Some(Value::Word(word)) => match word.text.as_str() {
                    "polar" => break Some(Chart::Polar),
                    "rect" => break Some(Chart::Rectangular),
                    _ => ports.push(word),
                },
                None => break None,
                _ => return self.bad_pull(command),
            }
        };
        let numbers = if chart.is_some() { 6 } else { 0 };
        if !(1..=2).contains(&ports.len()) || flat.positional.len() != numbers {
            return self.bad_pull(command);
        }
        for port in &ports {
            self.check_port(port)?;
        }
        if ports.len() == 2 && ports[0].text == ports[1].text {
            let message = "the load and the source are different ports";
            self.scopes.error(code::BAD_VALUE, message, ports[1].span);
            return None;
        }
        Some((ports, chart))
    }

    fn pull_settings<'a>(
        &mut self,
        scope: ScopeId,
        command: &Command,
        flat: &Flat<'a>,
        request: &mut PullRequest,
    ) -> Option<Loose<'a>> {
        let mut loose = Loose::default();
        for (name, values) in self.named_lists(flat)? {
            match (name, values) {
                ("fund", [value]) => {
                    request.frequency = self.above_zero(scope, value, "the frequency")?;
                }
                ("harmonics", [value]) => {
                    request.harmonics = self.count(scope, value, "the number of harmonics", 1)?;
                }
                ("points", [value]) => {
                    loose.points =
                        Some((self.count(scope, value, "the number of points", 1)?, value));
                }
                ("iterations", [value]) => {
                    request.iterations = self.count(scope, value, "the number of iterations", 1)?;
                }
                ("pull", [Value::Word(word)]) if word.text == "load" => {
                    request.pulled = PulledPort::Load;
                }
                ("pull", [Value::Word(word)]) if word.text == "source" => {
                    request.pulled = PulledPort::Source;
                }
                ("search", [value]) => request.search = self.search_step(scope, value)?,
                ("f2", [value]) => {
                    loose.second = Some(self.above_zero(scope, value, "the frequency")?);
                }
                ("harmonics2", [value]) => {
                    loose.harmonics =
                        Some(self.count(scope, value, "the number of harmonics", 1)?);
                }
                ("order", [value]) => {
                    loose.order = Some(self.count(scope, value, "the order", 1)?);
                }
                ("level2", [value]) => loose.level = Some(self.tone_level(scope, value)?),
                ("tuner", [value]) => loose.tuner = Some(value),
                ("files", _) => loose.files = values.iter().collect(),
                ("supply", _) => self.pull_supplies(command, values, request)?,
                _ => self.pull_reflection(scope, command, (name, values), request)?,
            }
        }
        Some(loose)
    }

    fn pull_supplies(
        &mut self,
        command: &Command,
        values: &[Value],
        request: &mut PullRequest,
    ) -> Option<()> {
        for value in values {
            let Value::Word(word) = value else { return self.bad_pull(command) };
            self.check_supply(word)?;
            if request.supplies.contains(&word.text) {
                return self.given_twice(&word.text, word.span);
            }
            request.supplies.push(word.text.clone());
        }
        Some(())
    }

    /// `other`, `gammah`, `gamma0` for the difference of two tones, or `gamma2` and so on.
    fn pull_reflection(
        &mut self,
        scope: ScopeId,
        command: &Command,
        (name, values): (&str, &[Value]),
        request: &mut PullRequest,
    ) -> Option<()> {
        let place = match name {
            "other" => &mut request.other,
            "gammah" => &mut request.beyond,
            "gamma0" => &mut request.at_difference,
            _ => {
                let number = name.strip_prefix("gamma").filter(|text| !text.starts_with('0'));
                let harmonic = number.and_then(|text| text.parse().ok());
                let Some(harmonic @ 2..) = harmonic else { return self.bad_pull(command) };
                let value = self.reflection(scope, command, values)?;
                request.at_harmonics.push((harmonic, value));
                return Some(());
            }
        };
        *place = self.reflection(scope, command, values)?;
        Some(())
    }

    fn second_tone(
        &mut self,
        command: &Command,
        loose: &Loose<'_>,
        request: &mut PullRequest,
    ) -> Option<()> {
        let Some(frequency) = loose.second else {
            let is_alone = loose.harmonics.is_some()
                || loose.order.is_some()
                || loose.level.is_some()
                || request.at_difference != Reflection::default();
            if !is_alone {
                return Some(());
            }
            let message = "`harmonics2`, `order`, `level2` and `gamma0` need a second tone `f2`";
            self.scopes.error(code::BAD_VALUE, message, command.name.span);
            return None;
        };
        let harmonics = loose.harmonics.unwrap_or(request.harmonics);
        let order = loose.order.unwrap_or(harmonics.max(request.harmonics));
        let message = if order < THIRD_ORDER || harmonics.min(request.harmonics) < 2 {
            "two tones need `harmonics` from 2 and an `order` from 3 on, for the products \
             `2 f1 - f2` and `2 f2 - f1`"
        } else if loose.level.is_some() && request.source.is_none() {
            "`level2` is the second tone of the source port, which is not named"
        } else {
            let level = 10.0_f64.powf(loose.level.unwrap_or(0.0) / 20.0);
            request.second = Some(SecondTone { frequency, harmonics, order, level });
            return Some(());
        };
        self.scopes.error(code::BAD_VALUE, message, command.name.span);
        None
    }

    /// Reads what files say about the pulled port.
    fn tuner_files(
        &mut self,
        command: &Command,
        loose: &Loose<'_>,
        request: &mut PullRequest,
    ) -> Option<()> {
        let name = match (request.pulled, &request.source) {
            (PulledPort::Source, Some(source)) => source,
            _ => &request.load,
        };
        let port = self.voltage_source(name).and_then(|source| source.port.as_ref());
        let z0 = port.map_or(50.0, |port| port.impedance);
        if let Some(value) = loose.tuner {
            let tuning = self.tuning(command, value, z0)?;
            self.note_ends(request, &tuning, value.span());
            request.tuner = Some(tuning);
        }
        let Places::Measured(places) = &mut request.places else {
            if loose.files.is_empty() {
                return Some(());
            }
            let message = "`files` are the points themselves; they take no grid";
            self.scopes.error(code::BAD_VALUE, message, command.name.span);
            return None;
        };
        if loose.files.is_empty() {
            return self.bad_pull(command);
        }
        if loose.tuner.is_some() {
            let message = "`tuner` belongs to a grid; each of `files` tells about all frequencies";
            self.scopes.error(code::BAD_VALUE, message, command.name.span);
            return None;
        }
        let second = request.second.map(|second| second.frequency);
        for value in &loose.files {
            let tuning = self.tuning(command, value, z0)?;
            for frequency in std::iter::once(request.frequency).chain(second) {
                if tuning.reflection(frequency).is_none() {
                    let file = &tuning.file;
                    let message = format!("`{file}` does not reach the frequency {frequency} Hz");
                    self.scopes.error(code::BAD_VALUE, message, value.span());
                    return None;
                }
            }
            places.push(tuning);
        }
        for (value, tuning) in loose.files.iter().zip(places.clone()) {
            self.note_ends(request, &tuning, value.span());
        }
        Some(())
    }

    /// Tells where a file has nothing for the harmonics and the difference of the tones.
    fn note_ends(&mut self, request: &PullRequest, tuning: &Tuning, span: Span) {
        let has = |frequency: f64| tuning.reflection(frequency).is_some();
        let harmonics = (2..=request.harmonics).map(f64::from);
        let missing = harmonics.map(|k| k * request.frequency).find(|&frequency| !has(frequency));
        let difference = request.second.map(|tone| (tone.frequency - request.frequency).abs());
        let difference = difference.filter(|&frequency| !has(frequency));
        let missing: Vec<String> =
            difference.into_iter().chain(missing).map(|value| format!("{value} Hz")).collect();
        if missing.is_empty() {
            return;
        }
        let message = format!(
            "`{}` has nothing at {} and beyond; `gamma0`, `gamma2` and so on and `gammah` count there",
            tuning.file,
            missing.join(" and at ")
        );
        self.scopes.warn(code::TUNER_ENDS, message, span);
    }

    fn tuning(&mut self, command: &Command, value: &Value, z0: f64) -> Option<Arc<Tuning>> {
        let (name, span): (&str, Span) = match value {
            Value::Word(word) => (&word.text, word.span),
            Value::Text(text, span) => (text, *span),
            Value::Expr(_) => return self.bad_pull(command),
        };
        self.scopes.tuning(name, z0, span).map(Arc::new)
    }

    fn tone_level(&mut self, scope: ScopeId, value: &Value) -> Option<f64> {
        let level = self.scopes.number(scope, value)?;
        if level.abs() <= MOST_LEVEL {
            return Some(level);
        }
        let message = "the level of the second tone is a number of decibels between -200 and 200";
        self.scopes.error(code::BAD_VALUE, message, value.span());
        None
    }

    /// Reports settings that do not go together.
    fn check_pull(&mut self, command: &Command, request: &PullRequest) -> Option<()> {
        if request.frequency == 0.0 {
            return self.bad_pull(command);
        }
        let is_source = request.pulled == PulledPort::Source;
        let highest = request.at_harmonics.iter().map(|(harmonic, _)| *harmonic).max();
        let message = if is_source && request.source.is_none() {
            "`pull=source` needs the source after the load"
        } else if request.other != Reflection::default() && request.source.is_none() {
            "`other` is the reflection coefficient of a second port, which is not named"
        } else if !is_source && request.other.magnitude == 1.0 {
            "a source with total reflection sends no power; `other` must be below 1"
        } else if let Some(message) = check_places(request, is_source) {
            message
        } else if highest.is_some_and(|harmonic| harmonic > request.harmonics) {
            "a reflection coefficient is given for a harmonic beyond the last one; ask for more \
             `harmonics`"
        } else {
            return Some(());
        };
        self.scopes.error(code::BAD_VALUE, message, command.name.span);
        None
    }

    fn bad_pull<T>(&mut self, command: &Command) -> Option<T> {
        self.bad_command(command, USAGE)?;
        None
    }

    /// `points start stop`.
    fn spread(&mut self, scope: ScopeId, values: &mut Positional) -> Option<Spread> {
        let count = values.next()?;
        let points = self.count(scope, &count, "the number of points", 1)?;
        let mut ends = [0.0; 2];
        for end in &mut ends {
            let value = values.next()?;
            *end = self.scopes.number(scope, &value)?;
            if !end.is_finite() {
                self.scopes.error(code::BAD_VALUE, "this is not a number", value.span());
                return None;
            }
        }
        let [start, stop] = ends;
        if points == 1 && start != stop {
            let message = "a single point needs the same start and stop";
            self.scopes.error(code::BAD_VALUE, message, count.span());
            return None;
        }
        Some(Spread { points, start, stop })
    }

    /// `(magnitude, degrees)`, or the magnitude alone.
    fn reflection(
        &mut self,
        scope: ScopeId,
        command: &Command,
        values: &[Value],
    ) -> Option<Reflection> {
        let (first, degrees) = match values {
            [magnitude] => (magnitude, 0.0),
            [magnitude, degrees] => (magnitude, self.scopes.number(scope, degrees)?),
            _ => return self.bad_pull(command),
        };
        let magnitude = self.scopes.number(scope, first)?;
        if !((0.0..=1.0).contains(&magnitude) && degrees.is_finite()) {
            let message = "a reflection coefficient has a magnitude from 0 to 1, then its phase";
            self.scopes.error(code::BAD_VALUE, message, first.span());
            return None;
        }
        Some(Reflection { magnitude, degrees })
    }

    fn search_step(&mut self, scope: ScopeId, value: &Value) -> Option<f64> {
        let step = self.scopes.number(scope, value)?;
        if step == 0.0 || (1e-6..=0.5).contains(&step) {
            return Some(step);
        }
        let message = "the last step of the search lies between 1e-6 and 0.5, or is 0 for none";
        self.scopes.error(code::BAD_VALUE, message, value.span());
        None
    }

    /// The independent voltage source with this name.
    fn voltage_source(&self, name: &str) -> Option<&SourceSpec> {
        let draft = self.drafts.iter().find(|draft| draft.spec.name == name)?;
        match &draft.spec.kind {
            ElementKind::VoltageSource(source) => Some(source),
            _ => None,
        }
    }

    fn check_port(&mut self, port: &Word) -> Option<()> {
        let found = self.voltage_source(&port.text);
        if self.incomplete || found.is_some_and(|source| source.port.is_some()) {
            return Some(());
        }
        let message = format!("`{}` is not a voltage source with `portnum`", port.text);
        self.scopes.error(code::BAD_REFERENCE, message, port.span);
        None
    }

    fn check_supply(&mut self, supply: &Word) -> Option<()> {
        let found = self.voltage_source(&supply.text);
        if self.incomplete || found.is_some_and(|source| source.port.is_none()) {
            return Some(());
        }
        let message = format!("`{}` is not a voltage source that could be a supply", supply.text);
        self.scopes.error(code::BAD_REFERENCE, message, supply.span);
        None
    }

    /// Warns of sources whose direct current gives power that `pdc` leaves out.
    fn check_other_supplies(&mut self, command: &Command) {
        let gives = |kind: &ElementKind| match kind {
            ElementKind::CurrentSource(source) => has_constant_part(source),
            ElementKind::VoltageSource(source) => {
                source.port.is_some() && has_constant_part(source)
            }
            _ => false,
        };
        let specs = self.drafts.iter().map(|draft| &draft.spec);
        let others = specs.filter(|spec| gives(&spec.kind));
        let names: Vec<String> = others.map(|spec| format!("`{}`", spec.name)).collect();
        if names.is_empty() {
            return;
        }
        let message = format!(
            "`pdc`, `efficiency` and `pae` leave out the power that the direct current of {} gives",
            shortened(&names)
        );
        let warning = Diagnostic::warning(code::POWER_LEFT_OUT, message, command.name.span);
        let help = "feed the circuit from voltage sources that are no ports";
        self.scopes.reports.push(warning.with_help(help));
    }

    /// Every voltage source that is no port, in the order of the netlist.
    fn supplies(&self) -> Vec<String> {
        let is_supply = |kind: &ElementKind| matches!(kind, ElementKind::VoltageSource(source) if source.port.is_none());
        let specs = self.drafts.iter().map(|draft| &draft.spec);
        specs.filter(|spec| is_supply(&spec.kind)).map(|spec| spec.name.clone()).collect()
    }
}

/// Whether a source gives anything at zero frequency in a steady state.
fn has_constant_part(source: &SourceSpec) -> bool {
    let value = match &source.waveform {
        Some(Waveform::Sin { vo, .. } | Waveform::Sffm { vo, .. } | Waveform::Am { vo, .. }) => *vo,
        Some(Waveform::Pulse { v1, v2, tr, tf, pw, per, .. }) => {
            v1 + (v2 - v1) * (pw + 0.5 * (tr + tf)) / per
        }
        Some(Waveform::Pwl { points, repeat, .. }) => mean_of_lines(points, *repeat),
        _ => source.dc.unwrap_or(0.0),
    };
    value.abs() > ROUNDING * largest_value(source)
}

/// The mean of straight lines from the time `repeat` on, or their last value if they do not repeat.
fn mean_of_lines(points: &[(f64, f64)], repeat: Option<f64>) -> f64 {
    let Some((end, last)) = points.last().copied() else { return 0.0 };
    let Some(start) = repeat.filter(|start| *start < end) else { return last };
    let parts = points.windows(2).filter(|pair| pair[0].0 >= start);
    parts.map(|pair| 0.5 * (pair[0].1 + pair[1].1) * (pair[1].0 - pair[0].0)).sum::<f64>()
        / (end - start)
}

/// The size of a waveform, beside which its mean may be nothing but rounding.
fn largest_value(source: &SourceSpec) -> f64 {
    match &source.waveform {
        Some(Waveform::Pulse { v1, v2, .. }) => v1.abs().max(v2.abs()),
        Some(Waveform::Pwl { points, .. }) => {
            points.iter().fold(0.0, |largest, point| point.1.abs().max(largest))
        }
        _ => 0.0,
    }
}

/// A few names, and how many more there are.
fn shortened(names: &[String]) -> String {
    let shown = names[..names.len().min(MOST_NAMED)].join(", ");
    match names.len().saturating_sub(MOST_NAMED) {
        0 => shown,
        others => format!("{shown} and {others} more"),
    }
}

/// What is wrong with the reflection coefficients of the pulled port.
fn check_places(request: &PullRequest, is_source: bool) -> Option<&'static str> {
    const NO_POWER: &str = "a source with total reflection sends no power; stay below 1";
    match &request.places {
        Places::Grid { chart, first, second } => {
            let size = first.start.abs().max(first.stop.abs());
            let is_polar = *chart == Chart::Polar;
            if is_polar && (first.start < 0.0 || first.stop < 0.0 || size > 1.0) {
                Some("the magnitude of a reflection coefficient lies between 0 and 1")
            } else if is_polar && is_source && size == 1.0 {
                Some(NO_POWER)
            } else if first.points.saturating_mul(second.points) > MOST_POINTS {
                Some("this grid has more than 10000 points")
            } else {
                None
            }
        }
        Places::Measured(files) => {
            let sends = |file: &Arc<Tuning>| {
                let reflection = file.reflection(request.frequency);
                reflection.is_some_and(|value| value.norm() < 1.0 - ROUNDING)
            };
            (is_source && !files.iter().all(sends)).then_some(NO_POWER)
        }
    }
}
