//! `.pss`, `.hb` and `.pnoise`. `.loadpull` is in `pull`, `.env` in `envelope`.

use ohmic_base::{Span, Unknown};
use ohmic_device::{
    AnalysisSpec, BalanceRequest, ElementKind, GateChargeModel, ModelCard, PeriodicNoiseRequest,
    PeriodicRequest, Probe, Tone, ToneNoiseRequest,
};
use ohmic_syntax::{Command, Value};

use crate::args::Flat;
use crate::code;
use crate::elaborate::Elaborator;
use crate::scope::ScopeId;

const PSS_USAGE: &str =
    "frequency settling_time node points harmonics [iterations [tolerance]] [uic]";
const HB_USAGE: &str =
    "f1 harmonics [points [iterations]] [f2=... [harmonics2=...] [order=...]] [osc=node]";
const PNOISE_USAGE: &str = "v(out) [source] dec|oct|lin points start stop fund=frequency \
                            [settle=...] [points=...] [iterations=...] [tolerance=...] \
                            [harmonic=...] [input=...] [osc=node] [uic]";
const TONES_USAGE: &str = "v(out) [source] dec|oct|lin points start stop fund=f1 f2=... \
                           harmonics=... [harmonics2=...] [order=...] [points=...] \
                           [iterations=...] [harmonic=...] [harmonic2=...] [input=...] \
                           [input2=...]";
const ONE_TONE_USAGE: &str = "v(out) [source] dec|oct|lin points start stop fund=frequency \
                              harmonics=... [points=...] [iterations=...] [harmonic=...] \
                              [input=...] [osc=node]";

const OSCILLATOR_INPUT: &str = "an oscillator has no input that its noise could refer to";
const OSCILLATOR_HARMONIC: &str = "phase noise lies around a harmonic from 1 on, not around zero";

/// Least number of time steps in a period for `.pnoise`, unless given.
const POINTS: u32 = 200;

/// Iterations of either method, unless given. That of `.pss` is ngspice's.
pub(super) const ITERATIONS: u32 = 50;
/// Default of ngspice for the difference between the ends of a period.
const TOLERANCE: f64 = 1e-3;
/// Largest count that can be written.
const MOST: f64 = 1e6;

/// What the statements for noise and for small signals by harmonic balance share.
pub(super) struct Tones {
    pub(super) steady: BalanceRequest,
    /// The output is next to this product of the tones.
    pub(super) product: [i32; 2],
    /// The input is next to this one, if it is given.
    pub(super) input: Option<[i32; 2]>,
}

impl Elaborator {
    pub(super) fn periodic(&mut self, scope: ScopeId, command: &Command) -> Option<()> {
        if self.has_noise_sources {
            let name = &command.name.text;
            let message = format!(
                "`.{name}` needs sources that repeat, which `trnoise` and `trrandom` do not"
            );
            self.scopes.error(code::UNSUPPORTED_COMMAND, message, command.name.span);
            return None;
        }
        if command.name.text != "env" && self.modulations().next().is_some() {
            let name = &command.name.text;
            let message = format!(
                "`.{name}` needs sources that repeat, which `vmrf` does not; `.env` follows it"
            );
            self.scopes.error(code::UNSUPPORTED_COMMAND, message, command.name.span);
            return None;
        }
        let analysis = match command.name.text.as_str() {
            "pss" => AnalysisSpec::PeriodicSteadyState(self.shooting(scope, command)?),
            "pnoise" => self.periodic_noise(scope, command)?,
            "pac" => AnalysisSpec::PeriodicAc(self.periodic_ac(scope, command)?),
            "pxf" => AnalysisSpec::PeriodicTransfer(self.periodic_transfer(scope, command)?),
            "loadpull" => AnalysisSpec::LoadPull(self.load_pull(scope, command)?),
            "env" => AnalysisSpec::Envelope(self.envelope(scope, command)?),
            _ => AnalysisSpec::HarmonicBalance(self.balance(scope, command)?),
        };
        self.note_gate_charge(command);
        self.requests.analyses.push(analysis);
        Some(())
    }

    /// `.pss frequency settling_time node points harmonics [iterations
    /// [tolerance]] [uic]`, in the order of ngspice. Its number of harmonics
    /// counts the constant part.
    fn shooting(&mut self, scope: ScopeId, command: &Command) -> Option<PeriodicRequest> {
        let mut flat = Flat::new(&command.args);
        let uic = take_uic(&mut flat);
        if !(5..=7).contains(&flat.positional.len()) {
            self.bad_command(command, PSS_USAGE)?;
        }
        let args: Vec<Value> = flat.positional.by_ref().collect();
        self.no_more(&flat)?;
        let frequency = self.above_zero(scope, &args[0], "the frequency")?;
        let settle = self.settling_time(scope, &args[1])?;
        let observed = self.observed(scope, &args[2])?;
        let points = self.count(scope, &args[3], "the number of points", 1)?;
        let rows = self.count(scope, &args[4], "the number of harmonics", 2)?;
        let iterations = match args.get(5) {
            Some(value) => self.count(scope, value, "the number of iterations", 1)?,
            None => ITERATIONS,
        };
        let tolerance = match args.get(6) {
            Some(value) => self.above_zero(scope, value, "the tolerance")?,
            None => TOLERANCE,
        };
        let harmonics = rows - 1;
        let points = self.enough_points(points, harmonics, &args[3]);
        Some(PeriodicRequest {
            frequency,
            settle,
            observed,
            points,
            harmonics,
            iterations,
            tolerance,
            uic,
        })
    }

    /// `.pnoise v(out[,reference]) [source] dec points start stop fund=...`: the
    /// form of `.noise`, with the settings of the steady state by name.
    fn periodic_noise(&mut self, scope: ScopeId, command: &Command) -> Option<AnalysisSpec> {
        let (output, rest) = self.noise_output(scope, command, PNOISE_USAGE)?;
        let mut flat = Flat::new(rest);
        let uic = take_uic(&mut flat);
        let is_scale = |word: Option<&str>| matches!(word, Some("dec" | "oct" | "lin"));
        let source = if is_scale(flat.positional.word(0)) {
            None
        } else {
            let Some(Value::Word(source)) = flat.positional.next() else {
                return self.bad_periodic_noise(command);
            };
            self.check_noise_source(&source)?;
            Some(source.text)
        };
        let sweep = self.frequencies(scope, command, &mut flat.positional)?;
        if flat.positional.len() > 0 {
            return self.bad_periodic_noise(command);
        }
        let is_given = |name| flat.assigned.iter().any(|(key, _)| key.name.text == name);
        if is_given("f2") || is_given("harmonics") {
            if uic {
                return self.no_shooting(command, "uic", command.name.span);
            }
            let usages = [TONES_USAGE, ONE_TONE_USAGE];
            let Tones { steady, product, input } =
                self.tone_settings(scope, command, &flat, usages)?;
            self.check_oscillator(command, &steady, product, source.is_some())?;
            if input.is_some() && source.is_none() {
                let message = "`input` needs a source that the noise refers to";
                self.scopes.error(code::BAD_VALUE, message, command.name.span);
                return None;
            }
            let input_product = input.unwrap_or(product);
            self.check_products_of(command, &steady, &[product, input_product])?;
            self.check_above_zero(command, &steady, product)?;
            let request =
                ToneNoiseRequest { output, source, sweep, product, input_product, steady };
            return Some(AnalysisSpec::ToneNoise(request));
        }
        let mut request = PeriodicNoiseRequest {
            output,
            source,
            sweep,
            harmonic: 0,
            input_harmonic: 0,
            oscillator: false,
            steady: PeriodicRequest {
                frequency: 0.0,
                settle: 0.0,
                observed: Probe::Voltage(output),
                points: POINTS,
                harmonics: 1,
                iterations: ITERATIONS,
                tolerance: TOLERANCE,
                uic,
            },
        };
        self.noise_settings(scope, command, &flat, &mut request)?;
        Some(AnalysisSpec::PeriodicNoise(request))
    }

    /// The settings of a steady state by harmonic balance, and the products next to which signals
    /// are observed and enter. `usages` are those for two tones and for one.
    pub(super) fn tone_settings(
        &mut self,
        scope: ScopeId,
        command: &Command,
        flat: &Flat<'_>,
        usages: [&str; 2],
    ) -> Option<Tones> {
        let mut steady = BalanceRequest {
            tones: Vec::new(),
            order: 0,
            points: None,
            iterations: ITERATIONS,
            oscillator: None,
        };
        let mut frequencies = [0.0; 2];
        let (mut harmonics, mut order, mut points) = ([None; 2], None, None);
        let (mut product, mut input) = ([0; 2], [None; 2]);
        let named = self.named(command, flat, usages[0])?;
        let is_given = |name| named.iter().any(|(given, _)| *given == name);
        for &(name, value) in &named {
            match name {
                "fund" => frequencies[0] = self.above_zero(scope, value, "the frequency")?,
                "f2" => frequencies[1] = self.above_zero(scope, value, "the frequency")?,
                "harmonics" | "harmonics2" => {
                    harmonics[usize::from(name == "harmonics2")] =
                        Some(self.count(scope, value, "the number of harmonics", 1)?);
                }
                "order" => order = Some(self.count(scope, value, "the order", 1)?),
                "points" => {
                    points = Some((self.count(scope, value, "the number of points", 1)?, value));
                }
                "iterations" => {
                    steady.iterations = self.count(scope, value, "the number of iterations", 1)?;
                }
                "harmonic" => product[0] = self.signed_harmonic(scope, value)?,
                "harmonic2" => product[1] = self.signed_harmonic(scope, value)?,
                "input" => input[0] = Some(self.signed_harmonic(scope, value)?),
                "input2" => input[1] = Some(self.signed_harmonic(scope, value)?),
                "osc" => steady.oscillator = Some(self.observed(scope, value)?),
                "settle" | "tolerance" => {
                    return self.no_shooting(command, name, value.span());
                }
                _ => return self.refuse(command, usages[0]),
            }
        }
        let (Some(first), true) = (harmonics[0], frequencies[0] > 0.0) else {
            return self.refuse(command, usages[0]);
        };
        let has_second = frequencies[1] > 0.0;
        if !has_second && ["harmonics2", "order", "harmonic2", "input2"].into_iter().any(is_given) {
            return self.refuse(command, usages[1]);
        }
        if steady.oscillator.is_some() && !is_given("harmonic") {
            product[0] = 1;
        }
        let counts = [first, harmonics[1].unwrap_or(first)];
        let tones = frequencies.into_iter().zip(counts).take(1 + usize::from(has_second));
        steady.tones = tones.map(|(frequency, harmonics)| Tone { frequency, harmonics }).collect();
        let highest = counts[0].max(counts[1]);
        steady.order = order.unwrap_or(highest);
        steady.points = points.map(|(points, value)| self.enough_points(points, highest, value));
        let is_apart = input.iter().any(Option::is_some);
        let input = is_apart.then(|| input.map(Option::unwrap_or_default));
        Some(Tones { steady, product, input })
    }

    /// Reports what does not go with the phase noise of an oscillator.
    fn check_oscillator(
        &mut self,
        command: &Command,
        steady: &BalanceRequest,
        product: [i32; 2],
        has_input: bool,
    ) -> Option<()> {
        let message = if steady.oscillator.is_none() {
            return Some(());
        } else if steady.tones.len() > 1 {
            "an oscillator with a second tone is not supported"
        } else if has_input {
            OSCILLATOR_INPUT
        } else if product[0] <= 0 {
            OSCILLATOR_HARMONIC
        } else {
            return Some(());
        };
        self.scopes.error(code::BAD_VALUE, message, command.name.span);
        None
    }

    /// Reports products that the steady state does not hold.
    pub(super) fn check_products_of(
        &mut self,
        command: &Command,
        steady: &BalanceRequest,
        products: &[[i32; 2]],
    ) -> Option<()> {
        let BalanceRequest { tones, order, .. } = steady;
        let is_kept = |[a, b]: [i32; 2]| {
            a.unsigned_abs() <= tones[0].harmonics
                && b.unsigned_abs() <= tones.get(1).map_or(0, |tone| tone.harmonics)
                && a.unsigned_abs() + b.unsigned_abs() <= *order
        };
        if products.iter().all(|&product| is_kept(product)) {
            return Some(());
        }
        let message = "the product of the output or the input is not among those of the steady \
                       state; ask for more `harmonics`, `harmonics2` or `order`";
        self.scopes.error(code::BAD_VALUE, message, command.name.span);
        None
    }

    /// Reports an output below zero, where a density of noise has no meaning of its own, and an
    /// envelope is that of the product above zero.
    pub(super) fn check_above_zero(
        &mut self,
        command: &Command,
        steady: &BalanceRequest,
        product: [i32; 2],
    ) -> Option<()> {
        let parts = steady.tones.iter().zip(product);
        if parts.map(|(tone, count)| f64::from(count) * tone.frequency).sum::<f64>() >= 0.0 {
            return Some(());
        }
        let message = "the product of the output lies below zero; change the signs of `harmonic` \
                       and `harmonic2`";
        self.scopes.error(code::BAD_VALUE, message, command.name.span);
        None
    }

    /// Reports a setting that only the search for one period has.
    fn no_shooting<T>(&mut self, command: &Command, name: &str, span: Span) -> Option<T> {
        let message = format!(
            "`{name}` does not go with `f2` or `harmonics`: `.{}` then finds the steady state by harmonic balance",
            command.name.text
        );
        self.scopes.error(code::BAD_VALUE, message, span);
        None
    }

    /// The settings of `.pnoise` that have a name.
    fn noise_settings(
        &mut self,
        scope: ScopeId,
        command: &Command,
        flat: &Flat<'_>,
        request: &mut PeriodicNoiseRequest,
    ) -> Option<()> {
        let steady = &mut request.steady;
        let (mut harmonic, mut input) = (None, None);
        for (name, value) in self.named(command, flat, PNOISE_USAGE)? {
            match name {
                "fund" => steady.frequency = self.above_zero(scope, value, "the frequency")?,
                "settle" => steady.settle = self.settling_time(scope, value)?,
                "points" => {
                    steady.points = self.count(scope, value, "the number of points", 1)?;
                }
                "iterations" => {
                    steady.iterations = self.count(scope, value, "the number of iterations", 1)?;
                }
                "tolerance" => steady.tolerance = self.above_zero(scope, value, "the tolerance")?,
                "harmonic" => harmonic = Some(self.count(scope, value, "the harmonic", 0)?),
                "input" => input = Some(self.signed_harmonic(scope, value)?),
                "osc" => {
                    steady.observed = self.observed(scope, value)?;
                    request.oscillator = true;
                }
                _ => return self.bad_periodic_noise(command),
            }
        }
        if steady.frequency == 0.0 {
            return self.bad_periodic_noise(command);
        }
        request.harmonic = harmonic.unwrap_or(u32::from(request.oscillator));
        request.input_harmonic = input.unwrap_or(request.harmonic as i32);
        steady.harmonics = request.harmonic.max(1);
        let message = if request.oscillator && request.source.is_some() {
            OSCILLATOR_INPUT
        } else if request.oscillator && request.harmonic == 0 {
            OSCILLATOR_HARMONIC
        } else if input.is_some() && request.source.is_none() {
            "`input` needs a source that the noise refers to"
        } else {
            return Some(());
        };
        self.scopes.error(code::BAD_VALUE, message, command.name.span);
        None
    }

    fn bad_periodic_noise<T>(&mut self, command: &Command) -> Option<T> {
        self.bad_command(command, PNOISE_USAGE)?;
        None
    }

    /// The settings that are given by name, each with a single value and only
    /// once.
    fn named<'a>(
        &mut self,
        command: &Command,
        flat: &Flat<'a>,
        usage: &str,
    ) -> Option<Vec<(&'a str, &'a Value)>> {
        let single = |(name, values): (&'a str, &'a [Value])| match values {
            [value] => Some((name, value)),
            _ => None,
        };
        let found: Option<Vec<_>> = self.named_lists(flat)?.into_iter().map(single).collect();
        if found.is_none() {
            self.bad_command(command, usage)?;
        }
        found
    }

    pub(super) fn given_twice<T>(&mut self, name: &str, span: Span) -> Option<T> {
        self.scopes.error(code::BAD_COMMAND, format!("`{name}` is given twice"), span);
        None
    }

    /// The settings that are given by name, each only once, with all their values.
    pub(super) fn named_lists<'a>(
        &mut self,
        flat: &Flat<'a>,
    ) -> Option<Vec<(&'a str, &'a [Value])>> {
        let mut found: Vec<(&str, &[Value])> = Vec::new();
        for &(key, values) in &flat.assigned {
            let name = key.name.text.as_str();
            if found.iter().any(|(earlier, _)| *earlier == name) {
                return self.given_twice(name, key.name.span);
            }
            found.push((name, values));
        }
        Some(found)
    }

    /// `.hb f1 harmonics [points [iterations]]`, in the order of the `hb` command
    /// of ngspice. The other settings have names: `f2`, `harmonics2` and `order`
    /// for a second tone, and `osc` for the node of an oscillator.
    fn balance(&mut self, scope: ScopeId, command: &Command) -> Option<BalanceRequest> {
        let mut flat = Flat::new(&command.args);
        if !(2..=4).contains(&flat.positional.len()) {
            self.bad_command(command, HB_USAGE)?;
        }
        let args: Vec<Value> = flat.positional.by_ref().collect();
        let first = Tone {
            frequency: self.above_zero(scope, &args[0], "the frequency")?,
            harmonics: self.count(scope, &args[1], "the number of harmonics", 1)?,
        };
        let mut points = match args.get(2) {
            Some(value) => Some(self.count(scope, value, "the number of points", 1)?),
            None => None,
        };
        let iterations = match args.get(3) {
            Some(value) => self.count(scope, value, "the number of iterations", 1)?,
            None => ITERATIONS,
        };
        let (mut second, mut harmonics2, mut order, mut oscillator) = (None, None, None, None);
        for (name, value) in self.named(command, &flat, HB_USAGE)? {
            match name {
                "f2" => second = Some(self.above_zero(scope, value, "the frequency")?),
                "harmonics2" => {
                    harmonics2 = Some(self.count(scope, value, "the number of harmonics", 1)?);
                }
                "order" => order = Some(self.count(scope, value, "the order", 1)?),
                "osc" => oscillator = Some(self.observed(scope, value)?),
                _ => return self.bad_balance(command),
            }
        }
        if second.is_none() && (harmonics2.is_some() || order.is_some()) {
            let message = "`harmonics2` and `order` need a second tone `f2`";
            self.scopes.error(code::BAD_VALUE, message, command.text_span);
            return None;
        }
        if second.is_some() && oscillator.is_some() {
            let message = "an oscillator with a second tone is not supported";
            self.scopes.error(code::UNSUPPORTED_COMMAND, message, command.text_span);
            return None;
        }
        let mut tones = vec![first];
        tones.extend(
            second.map(|frequency| Tone {
                frequency,
                harmonics: harmonics2.unwrap_or(first.harmonics),
            }),
        );
        let highest = tones.iter().map(|tone| tone.harmonics).fold(1, u32::max);
        if let (Some(asked), Some(value)) = (&mut points, args.get(2)) {
            *asked = self.enough_points(*asked, highest, value);
        }
        let order = order.unwrap_or(highest);
        Some(BalanceRequest { tones, order, points, iterations, oscillator })
    }

    fn bad_balance(&mut self, command: &Command) -> Option<BalanceRequest> {
        self.bad_command(command, HB_USAGE)?;
        None
    }

    /// A node, or a branch current as `v1#branch`.
    fn observed(&mut self, scope: ScopeId, value: &Value) -> Option<Probe> {
        let Value::Word(word) = value else {
            let message = "expected the name of a node or `element#branch`";
            self.scopes.error(code::BAD_COMMAND, message, value.span());
            return None;
        };
        if let Some(element) = word.text.strip_suffix("#branch") {
            return match self.measured(scope, element, word.span) {
                Ok((branch, _)) => Some(Probe::Current(branch)),
                Err(error) => {
                    self.missing(error);
                    None
                }
            };
        }
        let node = self.output_node(scope, &word.text, word.span)?;
        if node.is_ground() {
            let message = "ground shows no oscillation; name another node";
            self.scopes.error(code::BAD_VALUE, message, word.span);
            return None;
        }
        Some(Probe::Voltage([node, Unknown::GROUND]))
    }

    pub(super) fn settling_time(&mut self, scope: ScopeId, value: &Value) -> Option<f64> {
        let settle = self.scopes.number(scope, value)?;
        if settle.is_finite() && settle >= 0.0 {
            return Some(settle);
        }
        let message = "the settling time cannot be negative";
        self.scopes.error(code::BAD_VALUE, message, value.span());
        None
    }

    pub(super) fn signed_harmonic(&mut self, scope: ScopeId, value: &Value) -> Option<i32> {
        let number = self.scopes.number(scope, value)?;
        if number.fract() == 0.0 && number.abs() <= MOST {
            return Some(number as i32);
        }
        let message = "the harmonic must be a whole number";
        self.scopes.error(code::BAD_VALUE, message, value.span());
        None
    }

    pub(super) fn above_zero(&mut self, scope: ScopeId, value: &Value, what: &str) -> Option<f64> {
        let number = self.scopes.number(scope, value)?;
        if number.is_finite() && number > 0.0 {
            return Some(number);
        }
        let message = format!("{what} must be greater than zero");
        self.scopes.error(code::BAD_VALUE, message, value.span());
        None
    }

    pub(super) fn count(
        &mut self,
        scope: ScopeId,
        value: &Value,
        what: &str,
        least: u32,
    ) -> Option<u32> {
        let number = self.scopes.number(scope, value)?;
        if number.fract() == 0.0 && (f64::from(least)..=MOST).contains(&number) {
            return Some(number as u32);
        }
        let message = format!("{what} must be a whole number from {least} to {MOST}");
        self.scopes.error(code::BAD_VALUE, message, value.span());
        None
    }

    /// Raises the points of a period to what the harmonics need, as ngspice
    /// does, but says so.
    pub(super) fn enough_points(&mut self, points: u32, harmonics: u32, value: &Value) -> u32 {
        let least = 2 * harmonics + 1;
        if points < least {
            let message = format!("harmonic {harmonics} needs {least} points; using these");
            self.scopes.warn(code::MORE_POINTS, message, value.span());
        }
        points.max(least)
    }

    /// Tells when a MESFET or a MOS transistor of level 1 to 3 has another gate charge in this analysis
    /// than in `.tran`.
    fn note_gate_charge(&mut self, command: &Command) {
        let is_classic = |card: &ModelCard| match card.kind.as_str() {
            "nmos" | "pmos" => card.params.number("level").is_none_or(|level| level <= 3.0),
            "nmf" | "pmf" | "nhfet" | "phfet" => true,
            _ => false,
        };
        let mut specs = self.drafts.iter().map(|draft| &draft.spec);
        let has_meyer = specs.any(|spec| {
            matches!(spec.kind, ElementKind::Mosfet | ElementKind::Mesfet)
                && spec.model.as_deref().is_some_and(is_classic)
        });
        if self.options.gate_charge == GateChargeModel::Conserving || !has_meyer {
            return;
        }
        let name = &command.name.text;
        let message = format!(
            "`.{name}` uses the conserving gate charge for MESFETs, HFETs and MOS transistors of level 1 to 3, `.tran` does not"
        );
        let warning =
            ohmic_base::Diagnostic::warning(code::GATE_CHARGE, message, command.name.span)
                .with_help("`.options moscharge=conserving` gives both the same charge");
        self.scopes.reports.push(warning);
    }
}

/// Removes the word `uic` and tells whether it was there.
fn take_uic(flat: &mut Flat<'_>) -> bool {
    let is_uic = |value: &Value| matches!(value, Value::Word(word) if word.text == "uic");
    let uic = flat.positional.iter().any(is_uic);
    flat.positional.retain(|value| !is_uic(value));
    uic
}
