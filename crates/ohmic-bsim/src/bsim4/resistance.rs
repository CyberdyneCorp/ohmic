//! Resistances of gate and bulk, and those of source and drain that lie outside
//! the channel.
//!
//! Derived from `b4ld.c` and `b4temp.c` of BSIM4 4.8.3, 4.7.0, 4.6.5 and 4.5.0
//! of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::card::ScaledResistance;
use super::channel::Flowing;
use super::geometry::NO_RESISTANCE;
use super::instance::Instance;
use super::setup::Setup;
use crate::common::Notes;

/// Resistances of the bulk below this many ohms count as none.
const LOWEST_BODY_RESISTANCE: f64 = 1e-3;

/// `rdsmod=1`: resistances of source and drain that depend on gate and bulk.
#[derive(Clone, Copy, Debug)]
pub(super) struct OuterResistance {
    /// Size and lowest value in ohm, at source and drain.
    sides: [[f64; 2]; 2],
    /// Flat band between gate and diffusion in volts.
    flat: f64,
    by_gate: f64,
    by_bulk: f64,
}

impl OuterResistance {
    pub(super) fn new(setup: &Setup<'_>) -> Self {
        Self {
            sides: [setup.source_side, setup.drain_side],
            flat: setup.vfbsd,
            by_gate: setup.p.prwg,
            by_bulk: setup.p.prwb,
        }
    }

    /// Conductance in S in series with `fixed`, for the voltages of gate and
    /// bulk above the diffusion. `end` is 0 for the source and 1 for the drain.
    pub(super) fn conductance(&self, end: usize, fixed: f64, volts: [f64; 2]) -> Dual<2> {
        let [gate, bulk] = Dual::variables(volts);
        let above = gate - self.flat;
        let above = (above + (above.square() + 1e-4).sqrt()) * 0.5;
        let bias = (above * self.by_gate + 1.0).recip() - bulk * self.by_bulk;
        let [size, lowest] = self.sides[end];
        let ohms = (bias + (bias.square() + 0.01).sqrt()) * (0.5 * size) + lowest;
        fixed / (ohms * fixed + 1.0)
    }
}

/// Resistance of the gate: `rgatemod`.
#[derive(Clone, Copy, Debug)]
pub(super) struct GateResistance {
    /// Conductance of the electrode in S.
    pub(super) electrode: f64,
    law: i32,
    /// Factors `xrcrg1` for all fingers, and `xrcrg2` with the thermal voltage.
    factors: [f64; 2],
    used: bool,
    /// Capacitance of the channel in F.
    pub(super) channel: f64,
}

impl GateResistance {
    pub(super) fn new(setup: &Setup<'_>, instance: &Instance, notes: &mut Notes) -> Self {
        let (card, size, p) = (setup.card, &setup.size, &setup.p);
        let contacts = &card.contacts;
        let count = f64::from(instance.gate_contacts.unwrap_or(contacts.ngcon));
        let far = instance.gate_contact_distance.unwrap_or(contacts.xgw);
        let length = count * size.fingers * (size.length - contacts.xgl);
        let ohms = contacts.rshg * (far + size.weff_cj / 3.0 / count) / length;
        let law = instance.switches.gate.unwrap_or(card.choices.gate);
        if law != 0 && ohms <= 0.0 {
            let message = "`rgatemod` asks for a resistance of the gate, but `rshg` and the layout \
                           give none";
            notes.add("rshg", message.to_owned());
        }
        let late = [
            instance.switches.transient_nqs.unwrap_or(card.choices.transient_nqs),
            instance.switches.small_signal_nqs.unwrap_or(card.choices.small_signal_nqs),
        ];
        Self {
            electrode: if ohms > 0.0 { 1.0 / ohms } else { NO_RESISTANCE },
            law,
            factors: [p.xrcrg1 * size.fingers, p.xrcrg2 * setup.thermal],
            used: law > 1 || late != [0, 0],
            channel: card.oxide.capacitance * size.weff_cv * size.leff_cv * size.fingers,
        }
    }

    /// Conductance in S from the gate to the channel, if it is used.
    pub(super) fn channel_conductance(&self, at: &Flowing) -> Option<Dual<3>> {
        if !self.used {
            return None;
        }
        let [factor, thermal] = self.factors;
        let conductance = (at.gain * thermal + at.per_volt) * factor;
        Some(match self.law {
            2 => conductance * self.electrode / (conductance + self.electrode),
            _ => conductance,
        })
    }
}

/// Conductances of the bulk in S: `rbodymod`.
#[derive(Clone, Copy, Debug)]
pub(super) struct BodyResistance {
    /// From the bulk below the channel to the terminal, below the source and
    /// below the drain, then from the terminal to these two.
    pub(super) siemens: [f64; 5],
    /// Which of them make noise.
    pub(super) noisy: [bool; 5],
}

impl BodyResistance {
    pub(super) fn new(setup: &Setup<'_>, instance: &Instance) -> Self {
        let (card, own) = (&setup.card.body, &instance.body);
        let law = instance.switches.body.unwrap_or(setup.card.choices.body);
        if law != 2 {
            let ohms = [
                own.to_terminal.unwrap_or(card.to_terminal),
                own.to_source.unwrap_or(card.to_source),
                own.to_drain.unwrap_or(card.to_drain),
                own.terminal_to_source.unwrap_or(card.terminal_to_source),
                own.terminal_to_drain.unwrap_or(card.terminal_to_drain),
            ];
            let siemens = ohms.map(|ohms| conductance(ohms, card.gbmin));
            return Self { siemens, noisy: [true; 5] };
        }
        let size = &setup.size;
        let scale = [(size.leff * 1e6).ln(), (size.weff * 1e6).ln(), size.fingers.ln()];
        let one = |law: &ScaledResistance| conductance(law.at(scale), card.gbmin);
        let pair = |laws: &[ScaledResistance; 2]| {
            let [x, y] = laws.each_ref().map(|law| law.at(scale));
            conductance(x * y / (x + y), card.gbmin)
        };
        let to_terminal = pair(&card.scaled_to_terminal);
        let (sides, ends) = match card.described {
            1 => ([NO_RESISTANCE; 2], [card.gbmin; 2]),
            3 => ([one(&card.scaled_to_source), one(&card.scaled_to_drain)], [card.gbmin; 2]),
            _ => (
                [one(&card.scaled_to_source), one(&card.scaled_to_drain)],
                [pair(&card.scaled_terminal_to_source), pair(&card.scaled_terminal_to_drain)],
            ),
        };
        let (near, far) = (card.described >= 3, card.described == 5);
        Self {
            siemens: [to_terminal, sides[0], sides[1], ends[0], ends[1]],
            noisy: [true, near, near, far, far],
        }
    }
}

fn conductance(ohms: f64, least: f64) -> f64 {
    if ohms < LOWEST_BODY_RESISTANCE { NO_RESISTANCE } else { least + 1.0 / ohms }
}
