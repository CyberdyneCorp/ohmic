//! The parameters of a line that `.sens` differentiates by.
//!
//! Setting one changes what a line does at rest and for small signals, but not
//! its [`Memory`](super::Memory). For a transient analysis the line has to be
//! built again.

use ohmic_device::Tunable;

use super::law::Telegraph;
use super::{LineInstance, LineLaw};

/// What a line is made of, per unit of its length. The capacitance is nominal.
#[derive(Clone, Debug)]
enum Unit {
    Lossless {
        impedance: f64,
        delay: f64,
    },
    /// With what stands before the names: a colon if they belong to a model.
    Lossy(Telegraph, &'static str),
    /// Only the length can change, if it has a name.
    Several,
}

/// See the module.
#[derive(Clone, Debug)]
pub(super) struct Tuning {
    unit: Unit,
    length: f64,
    /// Nothing if the netlist gives no length.
    length_name: Option<&'static str>,
}

/// What another value does to the line.
pub(super) enum Tuned {
    /// Its only conductor has these totals.
    Single(Telegraph),
    /// Everything that is proportional to the length has this factor.
    Longer(f64),
}

impl Tuning {
    /// No parameters at all.
    pub(super) const fn none() -> Self {
        Self { unit: Unit::Several, length: 1.0, length_name: None }
    }

    /// The parameters of `instance`, whose `totals` belong to this `length`.
    pub(super) fn new(instance: &LineInstance, totals: Option<Telegraph>, length: f64) -> Self {
        let own_name = instance.name.rsplit('.').next().unwrap_or_default();
        let is_hspice = own_name.starts_with(['u', 'w']);
        let of_element = if is_hspice { "l" } else { "len" };
        let (unit, length_name) = match (&instance.law, totals) {
            (&LineLaw::Lossless { impedance, delay }, _) => {
                (Unit::Lossless { impedance, delay }, instance.length.map(|_| "l"))
            }
            (LineLaw::Lossy(card), Some(totals)) => {
                let prefix = if card.name == instance.name { "" } else { ":" };
                let of_model = if card.kind == "ltra" { ":len" } else { ":length" };
                let name = if instance.length.is_some() { of_element } else { of_model };
                let nominal = totals.with_nominal_capacitance();
                (Unit::Lossy(nominal.shortened(length), prefix), Some(name))
            }
            _ => {
                let name = if instance.length.is_some() { of_element } else { ":length" };
                (Unit::Several, Some(name))
            }
        };
        Self { unit, length, length_name }
    }

    pub(super) fn tunables(&self) -> Vec<Tunable> {
        let mut list = match &self.unit {
            Unit::Lossless { impedance, delay } => {
                let of_waves = |name, value| Tunable::new(name, value).reactive();
                vec![of_waves("z0", *impedance), of_waves("td", *delay)]
            }
            Unit::Lossy(law, prefix) => {
                // As for all models, zero is not worth a column.
                let parts = [
                    ("r", law.resistance, false),
                    ("l", law.inductance, true),
                    ("g", law.conductance, false),
                    ("c", law.capacitance, true),
                    ("rs", law.growth.skin, true),
                    ("gd", law.growth.leak, true),
                ];
                let given = parts.into_iter().filter(|(_, value, _)| *value > 0.0);
                let tunable = |(own, value, is_reactive)| {
                    let tunable = Tunable::new(format!("{prefix}{own}"), value);
                    if is_reactive { tunable.reactive() } else { tunable }
                };
                given.map(tunable).collect()
            }
            Unit::Several => Vec::new(),
        };
        let is_lossless = matches!(self.unit, Unit::Lossless { .. });
        list.extend(self.length_name.map(|name| {
            let length = Tunable::new(name, self.length);
            if is_lossless { length.reactive() } else { length }
        }));
        list
    }

    /// Takes over a value. Nothing if there is no such parameter, or if it
    /// cannot have this value.
    pub(super) fn set(&mut self, name: &str, value: f64) -> Option<Tuned> {
        if self.length_name == Some(name) {
            if !(value > 0.0 && value.is_finite()) {
                return None;
            }
            let factor = value / self.length;
            self.length = value;
            return Some(self.totals().map_or(Tuned::Longer(factor), Tuned::Single));
        }
        let place = match &mut self.unit {
            Unit::Lossless { impedance, .. } if name == "z0" => impedance,
            Unit::Lossless { delay, .. } if name == "td" => delay,
            Unit::Lossy(law, prefix) => match name.strip_prefix(*prefix)? {
                "r" => &mut law.resistance,
                "l" => &mut law.inductance,
                "g" => &mut law.conductance,
                "c" => &mut law.capacitance,
                "rs" => &mut law.growth.skin,
                "gd" => &mut law.growth.leak,
                _ => return None,
            },
            _ => return None,
        };
        if !(value > 0.0 && value.is_finite()) {
            return None;
        }
        *place = value;
        self.totals().map(Tuned::Single)
    }

    fn totals(&self) -> Option<Telegraph> {
        match &self.unit {
            Unit::Lossless { impedance, delay } => {
                Some(Telegraph::lossless(*impedance, delay * self.length))
            }
            Unit::Lossy(law, _) => Some(Telegraph::from_nominal(&law.shortened(1.0 / self.length))),
            Unit::Several => None,
        }
    }
}
