//! `T`, `O`, `Y`, `P` and `U`: transmission lines.
//!
//! A `U` becomes resistors with capacitors or diodes, so that every analysis
//! can handle it.

use std::sync::Arc;

use ohmic_base::{Diagnostic, Dialect, Unknown};
use ohmic_device::{ElementKind, ElementSpec, Layout as _, ModelCard, ParamSet, ParamValue};
use ohmic_event::{LineInstance, LineLaw};

use super::{Accepted, Parts};
use crate::code;
use crate::elaborate::{Elaborator, ElementInfo};
use crate::link::Link;

/// Fewest sections of a `U` whose number is not given.
const FEWEST_LUMPS: f64 = 3.0;
/// Length of a `T` in wavelengths at the frequency `f`.
const USUAL_LENGTH: f64 = 0.25;

/// What `Y` and `P` accept beside their model.
const LENGTH: Accepted = Accepted { numbers: &["len"], lists: &[], flags: &[] };

/// The parameters of a `urc` model, with the defaults of ngspice.
struct DiffusiveModel {
    /// Factor from one section to the next one towards the middle.
    growth: f64,
    /// The highest frequency of interest in hertz.
    highest_frequency: f64,
    /// Ohms per metre.
    resistance: f64,
    /// Farads per metre.
    capacitance: f64,
    /// Saturation current per metre. Above zero there are diodes in place of
    /// the capacitors.
    saturation: f64,
    /// Series resistance of the diodes per metre.
    series: f64,
}

impl DiffusiveModel {
    fn read(card: &ModelCard) -> Result<Self, String> {
        const NAMES: [&str; 6] = ["k", "fmax", "rperl", "cperl", "isperl", "rsperl"];
        if let Some((name, _)) = card.params.iter().find(|(name, _)| !NAMES.contains(name)) {
            return Err(format!("the model type `urc` has no parameter `{name}`"));
        }
        let get = |name: &str, default: f64| match card.params.get(name) {
            None => Ok(default),
            Some(ParamValue::Number(value)) if value.is_finite() && *value >= 0.0 => Ok(*value),
            Some(_) => Err(format!("`{name}` must be a number that is not negative")),
        };
        let model = Self {
            growth: get("k", 1.5)?,
            highest_frequency: get("fmax", 1e9)?,
            resistance: get("rperl", 1000.0)?,
            capacitance: get("cperl", 1e-12)?,
            saturation: get("isperl", 0.0)?,
            series: get("rsperl", 0.0)?,
        };
        if model.growth <= 1.0 {
            return Err(format!("`k` is {}, but it must be greater than 1", model.growth));
        }
        for (name, value) in [("rperl", model.resistance), ("cperl", model.capacitance)] {
            if value == 0.0 {
                return Err(format!("`{name}` must be greater than zero"));
            }
        }
        Ok(model)
    }

    /// Enough sections for the highest frequency.
    fn lumps(&self, length: f64) -> f64 {
        let step = (self.growth - 1.0) / self.growth;
        let turn = std::f64::consts::TAU * self.highest_frequency;
        let product = turn * self.resistance * self.capacitance * (length * step).powi(2);
        (product.ln() / self.growth.ln()).floor().max(FEWEST_LUMPS)
    }
}

impl Elaborator {
    /// What the elements of a line have in common.
    pub(super) fn line_info(&self, parts: &Parts<'_>) -> ElementInfo {
        ElementInfo {
            span: parts.span,
            letter: parts.letter,
            branch: None,
            inductance: None,
            copies: self.scopes[parts.scope].multiplier,
        }
    }

    /// `tname a b c d z0=... td=...`, or `f=... nl=...` for the delay. In HSPICE
    /// `l=...` multiplies `td`, and PSpice has losses.
    pub(super) fn lossless_line(&mut self, mut parts: Parts<'_>) -> Option<()> {
        const NAMES: Accepted = Accepted {
            numbers: &["z0", "zo", "td", "f", "nl", "rel", "abs"],
            lists: &["ic"],
            flags: &[],
        };
        const HSPICE_NAMES: Accepted =
            Accepted { numbers: &["z0", "zo", "td", "f", "nl", "l"], ..NAMES };
        let nodes = self.nodes(&mut parts)?;
        let params = match self.scopes.dialect {
            Dialect::Pspice => return self.pspice_line(parts, nodes),
            Dialect::Hspice => self.params(&mut parts, &HSPICE_NAMES)?,
            Dialect::Ngspice | Dialect::Ltspice => self.params(&mut parts, &NAMES)?,
        };
        self.ideal_line(parts, nodes, &params)
    }

    /// A `T` by its impedance and delay.
    pub(super) fn ideal_line(
        &mut self,
        parts: Parts<'_>,
        nodes: [Unknown; 4],
        params: &ParamSet,
    ) -> Option<()> {
        for name in ["rel", "abs"] {
            if params.get(name).is_some() {
                let message = format!("`{name}` of a line has no effect");
                self.scopes.warn(code::INFORMATION_IGNORED, message, parts.span);
            }
        }
        let Some(impedance) = params.number("z0").or(params.number("zo")) else {
            self.scopes.error(code::INCOMPLETE_ELEMENT, "this line needs `z0`", parts.span);
            return None;
        };
        let impedance = self.positive(impedance, "z0", parts.span)?;
        let delay = if let Some(delay) = params.number("td") {
            self.positive(params.number("l").unwrap_or(1.0), "l", parts.span)?;
            self.positive(delay, "td", parts.span)?
        } else if let Some(frequency) = params.number("f") {
            if params.get("l").is_some() {
                let message = "`l` of a line needs `td`, not `f`";
                self.scopes.error(code::BAD_VALUE, message, parts.span);
                return None;
            }
            let length = params.number("nl").unwrap_or(USUAL_LENGTH);
            let length = self.positive(length, "nl", parts.span)?;
            length / self.positive(frequency, "f", parts.span)?
        } else {
            let error = Diagnostic::error(
                code::INCOMPLETE_ELEMENT,
                "this line needs its delay `td`, or a frequency `f`",
                parts.span,
            );
            self.scopes.reports.push(error.with_help(
                "with `f` the line is `nl` wavelengths long at this frequency, or a quarter",
            ));
            return None;
        };
        self.finish_line(parts, nodes, LineLaw::Lossless { impedance, delay }, params)
    }

    /// `oname a b c d model [ic=...]`.
    pub(super) fn lossy_line(&mut self, parts: Parts<'_>) -> Option<()> {
        const NAMES: Accepted = Accepted { numbers: &[], lists: &["ic"], flags: &[] };
        self.modelled_line(parts, "ltra", &NAMES)
    }

    /// `yname a b c d model [len=...]`.
    pub(super) fn simple_lossy_line(&mut self, parts: Parts<'_>) -> Option<()> {
        self.modelled_line(parts, "txl", &LENGTH)
    }

    fn modelled_line(
        &mut self,
        mut parts: Parts<'_>,
        kind: &str,
        accepted: &Accepted,
    ) -> Option<()> {
        let nodes = self.nodes(&mut parts)?;
        let model = self.next_word(&mut parts)?;
        let model = self.scopes.model(parts.scope, &model, &[kind])?;
        let params = self.params(&mut parts, accepted)?;
        self.finish_line(parts, nodes, LineLaw::Lossy(model), &params)
    }

    pub(super) fn finish_line(
        &mut self,
        parts: Parts<'_>,
        nodes: [Unknown; 4],
        law: LineLaw,
        params: &ParamSet,
    ) -> Option<()> {
        let given = match params.get("ic") {
            None => None,
            Some(ParamValue::List(values)) if values.len() <= 4 => Some(values.as_slice()),
            Some(ParamValue::Number(value)) => Some(std::slice::from_ref(value)),
            Some(_) => {
                let message = "`ic` takes the voltage and current of the first end, then those of \
                               the second";
                self.scopes.error(code::BAD_VALUE, message, parts.span);
                return None;
            }
        };
        let start = given.map(|values| std::array::from_fn(|k| *values.get(k).unwrap_or(&0.0)));
        let info = self.line_info(&parts);
        // `l` is an inductance in PSpice, where `len` comes with it.
        let length = params.number("len").or(params.number("l"));
        let line = LineInstance {
            name: parts.name,
            nodes: nodes.to_vec(),
            law,
            length,
            start,
            copies: info.copies,
        };
        self.add_line(info, line)
    }

    /// `pname a1 a2 ... ra b1 b2 ... rb model [len=...]`.
    pub(super) fn coupled_line(&mut self, mut parts: Parts<'_>) -> Option<()> {
        let count = parts.args.positional.len();
        if count < 5 || count.is_multiple_of(2) {
            self.too_short(&parts);
            return None;
        }
        let nodes = self.node_list(&mut parts, count - 1)?;
        let model = self.next_word(&mut parts)?;
        let model = self.scopes.model(parts.scope, &model, &["cpl"])?;
        let params = self.params(&mut parts, &LENGTH)?;
        self.finish_coupled(parts, nodes, model, params.number("len"))
    }

    /// The next `count` nodes.
    pub(super) fn node_list(
        &mut self,
        parts: &mut Parts<'_>,
        count: usize,
    ) -> Option<Vec<Unknown>> {
        let node = |_| {
            let value = self.next(parts)?;
            self.terminal(parts.scope, &value)
        };
        (0..count).map(node).collect()
    }

    /// Adds coupled lines with a `cpl` card.
    pub(super) fn finish_coupled(
        &mut self,
        parts: Parts<'_>,
        nodes: Vec<Unknown>,
        card: Arc<ModelCard>,
        length: Option<f64>,
    ) -> Option<()> {
        let info = self.line_info(&parts);
        let line = LineInstance {
            name: parts.name,
            nodes,
            law: LineLaw::Coupled(card),
            length,
            start: None,
            copies: info.copies,
        };
        self.add_line(info, line)
    }

    /// `uname a b common model l=... n=...`.
    ///
    /// The sections grow by a factor from both ends to the middle. Each has a
    /// resistor, and between two of them is a capacitor to the common node.
    pub(super) fn diffusive_line(&mut self, mut parts: Parts<'_>) -> Option<()> {
        const NAMES: Accepted = Accepted { numbers: &["l", "n"], lists: &[], flags: &[] };
        let [first, last, common] = self.nodes(&mut parts)?;
        let word = self.next_word(&mut parts)?;
        let card = self.scopes.model(parts.scope, &word, &["urc"])?;
        let params = self.params(&mut parts, &NAMES)?;
        let Some(length) = params.number("l") else {
            self.scopes.error(code::INCOMPLETE_ELEMENT, "this line needs `l`", parts.span);
            return None;
        };
        let length = self.positive(length, "l", parts.span)?;
        let model = match DiffusiveModel::read(&card) {
            Ok(model) => model,
            Err(message) => {
                self.scopes.error(code::REJECTED_ELEMENT, message, parts.span);
                return None;
            }
        };
        let lumps = params.number("n").unwrap_or_else(|| model.lumps(length));
        // The middle section must still be finite as a multiple of the first.
        if !(lumps >= 1.0 && lumps.fract() == 0.0 && model.growth.powf(lumps) < 1e100) {
            let message =
                format!("`n` is {lumps}, but it must be a whole number from 1 that suits `k`");
            self.scopes.error(code::BAD_VALUE, message, parts.span);
            return None;
        }
        let info = self.line_info(&parts);
        self.register(info, &parts.name)?;
        let ladder = Ladder { info, name: &parts.name, common, model: &model, length };
        self.connected.extend([first, last, common]);
        self.ladder(&ladder, [first, last], lumps as i32)
    }

    fn ladder(&mut self, ladder: &Ladder<'_>, ends: [Unknown; 2], lumps: i32) -> Option<()> {
        let growth = ladder.model.growth;
        let size = |section: i32| growth.powi(section - 1);
        let half: f64 = (1..=lumps).map(size).sum();
        let resistance = ladder.model.resistance * ladder.length / (2.0 * half);
        // The two largest resistors meet at one capacitor.
        let share = 1.0 / (2.0 * half - size(lumps));
        let first_series = ladder.model.series * ladder.length * f64::from(lumps);
        let middle = self.layout.internal_node(ladder.name, &format!("hi{lumps}"));
        for (end, side) in ends.into_iter().zip(["lo", "hi"]) {
            let mut outer = end;
            for section in 1..=lumps {
                let inner = if section == lumps {
                    middle
                } else {
                    self.layout.internal_node(ladder.name, &format!("{side}{section}"))
                };
                let value = Some(resistance * size(section));
                let kind = ElementKind::Resistor { value };
                self.rung(ladder, format!("r{side}{section}"), kind, [outer, inner], None)?;
                if section < lumps {
                    let part = [share * size(section), first_series / size(section)];
                    self.storage(ladder, &format!("{side}{section}"), inner, part)?;
                }
                outer = inner;
            }
        }
        self.storage(
            ladder,
            &format!("hi{lumps}"),
            middle,
            [share * size(lumps), first_series / size(lumps)],
        )
    }

    /// A capacitor or diode with a `share` of the whole line. A diode also has
    /// a resistance `series`.
    fn storage(
        &mut self,
        ladder: &Ladder<'_>,
        label: &str,
        node: Unknown,
        [share, series]: [f64; 2],
    ) -> Option<()> {
        let DiffusiveModel { capacitance, saturation, .. } = *ladder.model;
        let ends = [node, ladder.common];
        let farads = capacitance * ladder.length * share;
        if saturation == 0.0 {
            let kind = ElementKind::Capacitor { value: Some(farads) };
            return self.rung(ladder, format!("c{label}"), kind, ends, None);
        }
        let mut params = ParamSet::default();
        for (name, value) in
            [("is", saturation * ladder.length * share), ("cjo", farads), ("rs", series)]
        {
            params.set(name, ParamValue::Number(value));
        }
        let name = format!("{}#d{label}", ladder.name);
        let card = ModelCard { name, kind: "d".to_owned(), params, bin: None };
        let card = Some(Arc::new(card));
        self.rung(ladder, format!("d{label}"), ElementKind::Diode, ends, card)
    }

    fn rung(
        &mut self,
        ladder: &Ladder<'_>,
        label: String,
        kind: ElementKind,
        ends: [Unknown; 2],
        model: Option<Arc<ModelCard>>,
    ) -> Option<()> {
        let mut params = ParamSet::default();
        if ladder.info.copies != 1.0 {
            params.set("m", ParamValue::Number(ladder.info.copies));
        }
        let name = format!("{}#{label}", ladder.name);
        let spec = ElementSpec { name, kind, terminals: ends.to_vec(), model, params };
        self.add(ladder.info, spec, Link::None)
    }
}

/// What all parts of a `U` share.
struct Ladder<'a> {
    info: ElementInfo,
    name: &'a str,
    common: Unknown,
    model: &'a DiffusiveModel,
    length: f64,
}
