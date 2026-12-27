//! `.loadpull`: harmonic balance for many reflection coefficients at a port.

use ohmic_device::{Chart, ElementKind, PullRequest, PulledPort, Reflection, SourceSpec, Spread};
use ohmic_syntax::{Command, Value, Word};

use super::periodic::ITERATIONS;
use crate::args::{Flat, Positional};
use crate::code;
use crate::elaborate::Elaborator;
use crate::scope::ScopeId;

const USAGE: &str = "load [source] polar|rect points start stop points start stop fund=frequency \
                     [pull=load|source] [harmonics=...] [points=...] [iterations=...] \
                     [gamma2=(magnitude,degrees)] ... [gammah=(magnitude,degrees)] \
                     [other=(magnitude,degrees)] [supply=(source,...)] [search=...]";

/// The highest harmonic unless given.
const HARMONICS: u32 = 10;
/// The last step of the search for an optimum unless given.
const SEARCH: f64 = 1e-3;
/// Most points of a grid. Each one is a steady state of its own.
const MOST_POINTS: u32 = 10_000;

impl Elaborator {
    /// `.loadpull load [source] polar magnitudes start stop phases start stop`,
    /// or the same with `rect` for real and imaginary part, then settings by name.
    pub(super) fn load_pull(&mut self, scope: ScopeId, command: &Command) -> Option<PullRequest> {
        let mut flat = Flat::new(&command.args);
        let mut ports: Vec<Word> = Vec::new();
        let chart = loop {
            match flat.positional.next() {
                Some(Value::Word(word)) => match word.text.as_str() {
                    "polar" => break Chart::Polar,
                    "rect" => break Chart::Rectangular,
                    _ => ports.push(word),
                },
                _ => return self.bad_pull(command),
            }
        };
        if !(1..=2).contains(&ports.len()) || flat.positional.len() != 6 {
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
        let first = self.spread(scope, &mut flat.positional)?;
        let second = self.spread(scope, &mut flat.positional)?;
        let mut names = ports.into_iter().map(|port| port.text);
        let mut request = PullRequest {
            load: names.next()?,
            source: names.next(),
            pulled: PulledPort::Load,
            chart,
            first,
            second,
            frequency: 0.0,
            harmonics: HARMONICS,
            points: None,
            iterations: ITERATIONS,
            at_harmonics: Vec::new(),
            beyond: Reflection::default(),
            other: Reflection::default(),
            supplies: Vec::new(),
            search: SEARCH,
        };
        self.pull_settings(scope, command, &flat, &mut request)?;
        self.check_pull(command, &request)?;
        if request.supplies.is_empty() {
            request.supplies = self.supplies();
        }
        Some(request)
    }

    fn pull_settings(
        &mut self,
        scope: ScopeId,
        command: &Command,
        flat: &Flat<'_>,
        request: &mut PullRequest,
    ) -> Option<()> {
        let mut points = None;
        for (name, values) in self.named_lists(flat)? {
            let what = "the number of";
            match (name, values) {
                ("fund", [value]) => {
                    request.frequency = self.above_zero(scope, value, "the frequency")?;
                }
                ("harmonics", [value]) => {
                    request.harmonics =
                        self.count(scope, value, &format!("{what} harmonics"), 1)?;
                }
                ("points", [value]) => {
                    points = Some((self.count(scope, value, &format!("{what} points"), 1)?, value));
                }
                ("iterations", [value]) => {
                    request.iterations =
                        self.count(scope, value, &format!("{what} iterations"), 1)?;
                }
                ("pull", [Value::Word(word)]) if word.text == "load" => {
                    request.pulled = PulledPort::Load;
                }
                ("pull", [Value::Word(word)]) if word.text == "source" => {
                    request.pulled = PulledPort::Source;
                }
                ("search", [value]) => request.search = self.search_step(scope, value)?,
                ("other", _) => request.other = self.reflection(scope, command, values)?,
                ("gammah", _) => request.beyond = self.reflection(scope, command, values)?,
                ("supply", _) => {
                    for value in values {
                        let Value::Word(word) = value else { return self.bad_pull(command) };
                        self.check_supply(word)?;
                        if request.supplies.contains(&word.text) {
                            return self.given_twice(&word.text, word.span);
                        }
                        request.supplies.push(word.text.clone());
                    }
                }
                _ => {
                    let number = name.strip_prefix("gamma").filter(|text| !text.starts_with('0'));
                    let harmonic = number.and_then(|text| text.parse().ok());
                    let Some(harmonic @ 2..) = harmonic else { return self.bad_pull(command) };
                    let value = self.reflection(scope, command, values)?;
                    request.at_harmonics.push((harmonic, value));
                }
            }
        }
        if let Some((points, value)) = points {
            request.points = Some(self.enough_points(points, request.harmonics, value));
        }
        Some(())
    }

    /// Reports settings that do not go together.
    fn check_pull(&mut self, command: &Command, request: &PullRequest) -> Option<()> {
        if request.frequency == 0.0 {
            return self.bad_pull(command);
        }
        let (first, last) = (request.first, request.second);
        let is_source = request.pulled == PulledPort::Source;
        let size = first.start.abs().max(first.stop.abs());
        let is_polar = request.chart == Chart::Polar;
        let highest = request.at_harmonics.iter().map(|(harmonic, _)| *harmonic).max();
        let message = if is_source && request.source.is_none() {
            "`pull=source` needs the source after the load"
        } else if request.other != Reflection::default() && request.source.is_none() {
            "`other` is the reflection coefficient of a second port, which is not named"
        } else if !is_source && request.other.magnitude == 1.0 {
            "a source with total reflection sends no power; `other` must be below 1"
        } else if is_polar && (first.start < 0.0 || first.stop < 0.0 || size > 1.0) {
            "the magnitude of a reflection coefficient lies between 0 and 1"
        } else if is_polar && is_source && size == 1.0 {
            "a source with total reflection sends no power; stay below 1"
        } else if first.points.saturating_mul(last.points) > MOST_POINTS {
            "this grid has more than 10000 points"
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

    /// Every voltage source that is no port, in the order of the netlist.
    fn supplies(&self) -> Vec<String> {
        let is_supply = |kind: &ElementKind| matches!(kind, ElementKind::VoltageSource(source) if source.port.is_none());
        let specs = self.drafts.iter().map(|draft| &draft.spec);
        specs.filter(|spec| is_supply(&spec.kind)).map(|spec| spec.name.clone()).collect()
    }
}
