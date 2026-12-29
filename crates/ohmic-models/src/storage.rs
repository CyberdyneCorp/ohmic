//! `C`, `L` and `K`: storage elements, which are linear unless a model of `PSpice`
//! says otherwise.

use ohmic_base::{MatrixSlot, SimResult, Unknown};
use ohmic_device::{
    DeviceModel, ElementKind, ElementSpec, EvalContext, Layout, ModelCard, Options, Stamps, Tunable,
};

use crate::dual::Dual;
use crate::params::{Reader, above_zero, check_kind, device_error, finite};
use crate::physics::{CELSIUS, InstanceTemperature, OXIDE_PERMITTIVITY, VACUUM_PERMITTIVITY};
use crate::stamp::{Flow, VoltageBranch};
use crate::tune::{Written, multiplier};

/// Parameters of a `.model name c` card.
#[derive(Debug)]
pub(crate) struct CapacitorModel {
    default: Option<f64>,
    per_area: f64,
    per_edge: f64,
    width: f64,
    length: f64,
    narrow: f64,
    short: f64,
    first: f64,
    second: f64,
    tnom: Option<f64>,
    curve: Curve,
}

impl CapacitorModel {
    /// Reads a model card for `instance`.
    pub(crate) fn read(instance: &str, card: &ModelCard) -> SimResult<Self> {
        let mut reader = Reader::model(instance, card);
        let relative = reader.number(&["di"])?.map(|di| di * VACUUM_PERMITTIVITY);
        let film = match reader.number(&["thick"])? {
            Some(thickness) if thickness > 0.0 => {
                relative.unwrap_or(OXIDE_PERMITTIVITY) / thickness
            }
            _ => 0.0,
        };
        let shrink = 2.0 * reader.or(&["del"], 0.0)?;
        let model = Self {
            default: reader.number(&["cap"])?,
            per_area: reader.or(&["cj", "cox"], film)?,
            per_edge: reader.or(&["cjsw", "capsw"], 0.0)?,
            width: reader.positive(&["defw", "w"], 10e-6)?,
            length: reader.magnitude(&["defl", "l"], 0.0)?,
            narrow: reader.or(&["narrow"], shrink)?,
            short: reader.or(&["short"], shrink)?,
            first: reader.or(&["tc1"], 0.0)?,
            second: reader.or(&["tc2"], 0.0)?,
            tnom: reader.number(&["tnom", "tref"])?.map(|celsius| celsius + CELSIUS),
            curve: Curve::read(&mut reader, ["vc1", "vc2"])?,
        };
        reader.choice(&["level"], &[1])?;
        reader.finish(&[])?;
        Ok(model)
    }
}

/// How a value depends on the voltage of a capacitor or on the current of an
/// inductor, `x`: with the factor `1 + first x + second x^2`. This is the rule of
/// the reference guide of `PSpice` for its models `CAP` and `IND`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Curve {
    first: f64,
    second: f64,
}

impl Curve {
    fn read(reader: &mut Reader<'_>, names: [&'static str; 2]) -> SimResult<Self> {
        let [first, second] = names;
        Ok(Self { first: reader.or(&[first], 0.0)?, second: reader.or(&[second], 0.0)? })
    }

    fn is_straight(self) -> bool {
        self == Self::default()
    }

    /// The charge or flux for a value of one, with its derivative by `x`.
    fn content(self, x: f64) -> Dual<1> {
        let Self { first, second } = self;
        Dual {
            value: x * (1.0 + x * (first / 2.0 + x * second / 3.0)),
            slope: [1.0 + x * (first + x * second)],
        }
    }
}

/// A capacitor.
#[derive(Clone, Debug)]
pub(crate) struct Capacitor {
    name: String,
    model: Option<Written<CapacitorModel>>,
    value: Option<f64>,
    length: Option<f64>,
    width: Option<f64>,
    trim: Trim,
    ends: [Unknown; 2],
    flow: Flow<1>,
    /// Capacitance at the device temperature, with multiplier.
    farads: f64,
}

/// What capacitors and inductors have in common.
#[derive(Clone, Copy, Debug)]
struct Trim {
    multiplier: f64,
    scale: f64,
    first: Option<f64>,
    second: Option<f64>,
    initial: Option<f64>,
    temperature: InstanceTemperature,
}

impl Trim {
    fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        Ok(Self {
            multiplier: reader.positive(&["m"], 1.0)?,
            scale: reader.positive(&["scale"], 1.0)?,
            first: reader.number(&["tc1"])?,
            second: reader.number(&["tc2"])?,
            initial: reader.number(&["ic"])?,
            temperature: InstanceTemperature::read(reader)?,
        })
    }

    /// Temperature and scale factor, given the model's coefficients.
    fn factor(&self, name: &str, tnom: Option<f64>, first: f64, second: f64) -> SimResult<f64> {
        let heating = self.temperature.heating(name, tnom)?;
        let (first, second) = (self.first.unwrap_or(first), self.second.unwrap_or(second));
        Ok(heating.polynomial(first, second) * self.scale)
    }

    fn set(&mut self, instance: &str, name: &str, value: f64) -> SimResult<bool> {
        match name {
            "m" => self.multiplier = above_zero(instance, name, value)?,
            "scale" => self.scale = above_zero(instance, name, value)?,
            "tc1" => self.first = Some(finite(instance, name, value)?),
            "tc2" => self.second = Some(finite(instance, name, value)?),
            "ic" => self.initial = Some(finite(instance, name, value)?),
            _ => return Ok(self.temperature.set(name, value)),
        }
        Ok(true)
    }

    fn tunables(&self) -> impl Iterator<Item = Tunable> {
        let drifts = self.first.or(self.second).is_some();
        let own = [
            ("temp", drifts.then(|| self.temperature.kelvin() - CELSIUS)),
            ("tc1", self.first),
            ("tc2", self.second),
        ];
        let own = own.into_iter().filter_map(|(name, value)| Some(Tunable::new(name, value?)));
        multiplier(self.multiplier).into_iter().chain(own)
    }

    fn query(&self, name: &str) -> Option<f64> {
        match name {
            "m" => Some(self.multiplier),
            "ic" => self.initial,
            "temp" => Some(self.temperature.kelvin() - CELSIUS),
            _ => None,
        }
    }
}

impl Capacitor {
    /// Builds a capacitor whose value may also come from its model.
    pub(crate) fn new(
        spec: &ElementSpec,
        ends: [Unknown; 2],
        value: Option<f64>,
        model: Option<Written<CapacitorModel>>,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let capacitor = Self {
            name: spec.name.clone(),
            model,
            value: reader.number(&["c", "cap", "capacitance"])?.or(value),
            length: reader.number(&["l"])?,
            width: reader.number(&["w"])?,
            trim: Trim::read(&mut reader)?,
            ends,
            flow: Flow::storing(layout, ends, &[ends]),
            farads: 0.0,
        };
        reader.finish(&[])?;
        Ok(capacitor)
    }

    /// Capacitance at the device temperature, with multiplier.
    pub(crate) const fn farads(&self) -> f64 {
        self.farads
    }

    /// Capacitance before temperature, scale and multiplier.
    fn nominal(&self) -> SimResult<f64> {
        if let Some(value) = self.value {
            return Ok(value);
        }
        let Some(model) = &self.model else {
            return Err(device_error(&self.name, "the capacitance is missing"));
        };
        if let Some(default) = model.default {
            return Ok(default);
        }
        let length = self.length.unwrap_or(model.length) - model.short;
        let width = self.width.unwrap_or(model.width) - model.narrow;
        if length <= 0.0 || width <= 0.0 {
            let message = "neither a capacitance nor a usable `l` and `w` is given";
            return Err(device_error(&self.name, message));
        }
        Ok(model.per_area * length * width + model.per_edge * 2.0 * (length + width))
    }

    fn curve(&self) -> Curve {
        self.model.as_ref().map_or_else(Curve::default, |model| model.curve)
    }

    fn refresh(&mut self) -> SimResult<()> {
        let (tnom, first, second) =
            self.model.as_ref().map_or((None, 0.0, 0.0), |m| (m.tnom, m.first, m.second));
        let factor = self.trim.factor(&self.name, tnom, first, second)?;
        self.farads = self.nominal()? * factor * self.trim.multiplier;
        Ok(())
    }
}

impl DeviceModel for Capacitor {
    fn name(&self) -> &str {
        &self.name
    }

    fn is_linear(&self) -> bool {
        self.curve().is_straight()
    }

    fn is_proportional(&self) -> bool {
        self.is_linear()
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.trim.temperature.update(&self.name, options)?;
        self.refresh()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let given = self.trim.initial.filter(|_| cx.from_initial_conditions);
        let voltage = given.unwrap_or_else(|| cx.across(self.ends[0], self.ends[1]));
        let charge = self.curve().content(voltage) * self.farads;
        self.flow.charge(out, 1.0, charge);
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let mut next = self.clone();
        match name {
            "c" | "cap" | "capacitance" => next.value = Some(finite(&self.name, name, value)?),
            "l" => next.length = Some(above_zero(&self.name, name, value)?),
            "w" => next.width = Some(above_zero(&self.name, name, value)?),
            _ if next.trim.set(&self.name, name, value)? => {}
            _ => {
                let Some(model) = &mut next.model else { return Ok(false) };
                if !model.change(name, value, |card| CapacitorModel::read(&self.name, card))? {
                    return Ok(false);
                }
            }
        }
        next.refresh()?;
        *self = next;
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        let value = self.nominal().ok().map(|farads| Tunable::new("c", farads).principal());
        let size = [("l", self.length), ("w", self.width)];
        let mut list: Vec<_> = value.into_iter().chain(self.trim.tunables()).collect();
        list.extend(size.iter().filter_map(|&(name, value)| Some(Tunable::new(name, value?))));
        list.extend(self.model.iter().flat_map(Written::tunables));
        list.into_iter().map(Tunable::reactive).collect()
    }

    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let voltage = cx.across(self.ends[0], self.ends[1]);
        match name {
            "c" | "cap" | "capacitance" => self.nominal().ok(),
            "v" => Some(voltage),
            "q" => Some(self.farads * self.curve().content(voltage).value),
            _ => self.trim.query(name),
        }
    }
}

/// The value of an inductor and everything that changes it.
#[derive(Clone, Debug)]
struct Inductance {
    name: String,
    nominal: f64,
    trim: Trim,
    model_first: f64,
    model_second: f64,
    tnom: Option<f64>,
    curve: Curve,
}

impl Inductance {
    fn read(spec: &ElementSpec, value: f64) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let nominal = reader.number(&["l", "inductance"])?.unwrap_or(value);
        let trim = Trim::read(&mut reader)?;
        // The value follows from the size of the coil before the element gets here.
        reader.number(&["nt"])?;
        reader.finish(&[])?;
        let mut inductance = Self {
            name: spec.name.clone(),
            nominal,
            trim,
            model_first: 0.0,
            model_second: 0.0,
            tnom: None,
            curve: Curve::default(),
        };
        if let Some(card) = &spec.model {
            check_kind(&spec.name, card, &["l"])?;
            let mut reader = Reader::model(&spec.name, card);
            inductance.model_first = reader.or(&["tc1"], 0.0)?;
            inductance.model_second = reader.or(&["tc2"], 0.0)?;
            inductance.tnom = reader.number(&["tnom", "tref"])?.map(|celsius| celsius + CELSIUS);
            inductance.curve = Curve::read(&mut reader, ["il1", "il2"])?;
            for of_the_coil in ["ind", "csect", "dia", "length", "nt", "mu"] {
                reader.number(&[of_the_coil])?;
            }
            reader.finish(&[])?;
        }
        Ok(inductance)
    }

    /// The ratio of the effective inductance to the nominal one.
    fn factor(&self) -> SimResult<f64> {
        let factor =
            self.trim.factor(&self.name, self.tnom, self.model_first, self.model_second)?;
        Ok(factor / self.trim.multiplier)
    }
}

/// An inductor. Its branch equation is `v - d(L i)/dt = 0`.
#[derive(Clone, Debug)]
pub(crate) struct Inductor {
    inductance: Inductance,
    branch: VoltageBranch,
    diagonal: MatrixSlot,
    /// Inductance at the device temperature, with multiplier.
    henries: f64,
}

impl Inductor {
    /// Builds an inductor.
    pub(crate) fn new(
        spec: &ElementSpec,
        ends: [Unknown; 2],
        value: f64,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let inductance = Inductance::read(spec, value)?;
        let branch = VoltageBranch::new(layout, &spec.name, ends);
        let diagonal = layout.entry(branch.current, branch.current);
        Ok(Self { inductance, branch, diagonal, henries: value })
    }

    /// Inductance at the device temperature, with multiplier.
    pub(crate) const fn henries(&self) -> f64 {
        self.henries
    }

    /// The flux with its derivative by the current, of which each of `m`
    /// inductors in parallel has a part.
    fn flux(&self, current: f64) -> Dual<1> {
        let Inductance { curve, trim, .. } = &self.inductance;
        if curve.is_straight() {
            return Dual { value: self.henries * current, slope: [self.henries] };
        }
        let one = curve.content(current / trim.multiplier);
        Dual {
            value: self.henries * trim.multiplier * one.value,
            slope: [self.henries * one.slope[0]],
        }
    }

    fn refresh(&mut self) -> SimResult<()> {
        self.henries = self.inductance.nominal * self.inductance.factor()?;
        Ok(())
    }
}

impl DeviceModel for Inductor {
    fn name(&self) -> &str {
        &self.inductance.name
    }

    fn is_linear(&self) -> bool {
        self.inductance.curve.is_straight()
    }

    fn is_proportional(&self) -> bool {
        self.is_linear()
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.inductance.trim.temperature.update(&self.inductance.name, options)?;
        self.refresh()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        self.branch.stamp(cx, out);
        let flux = self.flux(cx.at(self.branch.current));
        out.add_q(self.branch.current, -flux.value);
        out.add_c(self.diagonal, -flux.slope[0]);
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let mut next = self.clone();
        match name {
            "l" | "inductance" => next.inductance.nominal = finite(self.name(), name, value)?,
            _ if next.inductance.trim.set(self.name(), name, value)? => {}
            _ => return Ok(false),
        }
        next.refresh()?;
        *self = next;
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        let value = Tunable::new("l", self.inductance.nominal).principal();
        let trim = self.inductance.trim.tunables();
        std::iter::once(value).chain(trim).map(Tunable::reactive).collect()
    }

    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let current = cx.at(self.branch.current);
        match name {
            "l" | "inductance" => Some(self.inductance.nominal),
            "i" => Some(current),
            "v" => Some(self.branch.voltage(cx)),
            "flux" => Some(self.flux(current).value),
            _ => self.inductance.trim.query(name),
        }
    }
}

/// Mutual inductance between two inductors.
///
/// The mutual inductance is given for the nominal values of the inductors. It
/// follows their temperature, scale and multiplier so that the coupling
/// coefficient stays the same. ngspice leaves the multiplier out, which can
/// push the coefficient above one.
#[derive(Clone, Debug)]
pub(crate) struct Coupling {
    name: String,
    nominal: f64,
    windings: [Inductance; 2],
    branches: [Unknown; 2],
    slots: [MatrixSlot; 2],
    /// Mutual inductance at the device temperature.
    henries: f64,
}

impl Coupling {
    /// Builds a coupling between two inductors, which are looked up in `elements`.
    pub(crate) fn new(
        spec: &ElementSpec,
        branches: [Unknown; 2],
        mutual: f64,
        elements: &[ElementSpec],
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let nominal = reader.number(&["mutual"])?.unwrap_or(mutual);
        reader.finish(&[])?;
        if branches[0] == branches[1] {
            return Err(device_error(&spec.name, "an inductor cannot be coupled to itself"));
        }
        Ok(Self {
            name: spec.name.clone(),
            nominal,
            windings: [
                winding(spec, branches[0], elements, layout)?,
                winding(spec, branches[1], elements, layout)?,
            ],
            branches,
            slots: [layout.entry(branches[0], branches[1]), layout.entry(branches[1], branches[0])],
            henries: nominal,
        })
    }

    /// The geometric mean of the two nominal inductances.
    fn mean(&self) -> f64 {
        (self.windings[0].nominal * self.windings[1].nominal).abs().sqrt()
    }

    fn refresh(&mut self) -> SimResult<()> {
        let factor = self.windings[0].factor()? * self.windings[1].factor()?;
        self.henries = self.nominal * factor.abs().sqrt();
        Ok(())
    }
}

/// Finds the inductor that owns `branch`.
fn winding(
    spec: &ElementSpec,
    branch: Unknown,
    elements: &[ElementSpec],
    layout: &mut dyn Layout,
) -> SimResult<Inductance> {
    for element in elements {
        if let ElementKind::Inductor { value } = element.kind
            && layout.branch(&element.name) == branch
        {
            let inductance = Inductance::read(element, value)?;
            if !inductance.curve.is_straight() {
                let message = format!(
                    "`{}` has an inductance that depends on its current, so it cannot be coupled",
                    element.name
                );
                return Err(device_error(&spec.name, message));
            }
            return Ok(inductance);
        }
    }
    Err(device_error(&spec.name, "a coupled branch does not belong to an inductor"))
}

impl DeviceModel for Coupling {
    fn name(&self) -> &str {
        &self.name
    }

    fn is_linear(&self) -> bool {
        true
    }

    fn is_proportional(&self) -> bool {
        true
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        for winding in &mut self.windings {
            winding.trim.temperature.update(&winding.name, options)?;
        }
        self.refresh()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let [first, second] = self.branches;
        out.add_q(first, -self.henries * cx.at(second));
        out.add_q(second, -self.henries * cx.at(first));
        out.add_c(self.slots[0], -self.henries);
        out.add_c(self.slots[1], -self.henries);
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let value = finite(&self.name, name, value)?;
        match name {
            "mutual" => self.nominal = value,
            "k" => self.nominal = value * self.mean(),
            _ => return Ok(false),
        }
        self.refresh()?;
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        vec![Tunable::new("k", self.nominal / self.mean()).principal().reactive()]
    }

    fn query(&self, name: &str, _cx: &EvalContext<'_>) -> Option<f64> {
        match name {
            "mutual" => Some(self.nominal),
            "k" => Some(self.nominal / self.mean()),
            _ => None,
        }
    }
}
