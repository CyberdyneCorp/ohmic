//! One transistor of BSIMDD 2.1 or BSIMFD 2.1 as the shared device sees it.
//!
//! How the parts add up is derived from `b3soiddld.c` of BSIMDD 2.1,
//! `b3soifdld.c` of BSIMFD 2.1 and `b3soiddnoi.c` of the UC Berkeley BSIM
//! Research Group, and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_device::ModelCard;
use ohmic_models::kit::{Dual, Reader};

use super::super::super::instance::Instance;
use super::super::super::law::{ChannelNoise, Evaluation, Law, Point, Query, Stored};
use super::super::super::nodes::Shape;
use super::super::channel::Channel;
use super::super::film::{Body, Seen};
use super::super::model::{Details, Model as Base};
use super::super::thermal::Thermal;
use super::super::threshold::{D, Setup, heat};
use super::card::{Card, SHARED, own};
use super::charge::Charging;
use super::film::{Film, Potentials};
use super::leakage::{Densities, Leakage, impact, leakage, to_contact};
use super::parameters::Sized as Values;
use crate::common::{Notes, above_a_twentieth, keep_above, smooth_max};

const NONE: D = Dual::constant(0.0);

/// A transistor at the ambient temperature.
#[derive(Clone, Debug)]
pub(in crate::soi) struct Model {
    base: Base,
    p: Values,
    film: Film,
    densities: Densities,
    /// Resistances of the body for 1 √V of depletion and of its contact in ohm.
    body: [f64; 2],
    /// Thermal resistance in K/W and capacitance in J/K.
    heat: [f64; 2],
    shape: Shape,
}

impl Model {
    /// The channel with the body at the potentials `at`.
    fn channel(&self, setup: &Setup<'_>, seen: Seen, at: &Potentials) -> Channel {
        let body = Body { voltage: at.body, bounded: at.effective, effective: at.effective };
        let across = (heat(setup.thermal.potential) - at.effective).sqrt();
        let gate = setup.controlled(seen, body, across);
        let mut bulk_charge = [NONE; 2];
        if setup.size.p.a0 != 0.0 {
            let effect = 0.5 * setup.fixed.long.k1 / heat(setup.thermal.root);
            let [constant, by_gate] = setup.bulk_shares(&gate).map(|share| effect * share);
            bulk_charge = [constant, constant - by_gate];
        }
        let by_body = above_a_twentieth(at.effective * setup.size.p.keta);
        let [constant, whole] = bulk_charge.map(|charge| keep_above(charge, 0.01) / by_body + 1.0);
        // The part of the channel over a film that is not fully depleted.
        let reach = (gate.drive + heat(setup.thermal.voltage) * 2.0) * self.p.abp;
        let left = smooth_max(1.0 - (at.body - at.least) / reach - 0.2, 0.04);
        let share = 1.0 - left;
        let share = share * (share * self.p.mxc + (1.0 - self.p.mxc));
        let acting = share * whole + (1.0 - share) * self.film.bulk_charge;
        setup.carrying(gate, [constant, acting])
    }
}

impl Law for Model {
    type Card = Card;
    type Details = Details;

    fn read(instance: &str, card: &ModelCard) -> SimResult<Card> {
        Card::read(instance, card)
    }

    fn parse(reader: &mut Reader<'_>, _card: &ModelCard) -> SimResult<()> {
        SHARED.name(reader)?;
        own(reader).map(|_| ())
    }

    fn polarity(card: &Card) -> f64 {
        Base::polarity(&card.base)
    }

    fn new(name: &str, card: &Card, instance: &Instance, notes: &mut Notes) -> SimResult<Self> {
        let base = Base::new(name, &card.base, instance, notes)?;
        let (c, d) = (&card.base.plain, &base.size.d);
        let p = card.scales.at(d.inverse(card.base.micrometres));
        let [resistive, capacitive] = instance.thermal(card.base.heat);
        let kelvin = Dual::constant(base.heating.actual);
        Ok(Self {
            film: Film::new(card),
            densities: Densities::new(&card.plain, &p, kelvin, base.heating.nominal),
            body: [c.rbody * d.width / d.length, instance.contacts.squares * c.rbsh],
            heat: [resistive * (c.tbox / c.tsi).sqrt() / d.width, capacitive * c.tsi],
            shape: Shape { depleted: card.is_full, contact_by_bias: true, ..base.shape() },
            p,
            base,
        })
    }

    fn shape(&self) -> Shape {
        self.shape
    }

    fn threshold(&self, card: &Card) -> f64 {
        self.base.threshold(&card.base)
    }

    fn evaluate(&self, card: &Card, point: &Point) -> (Evaluation, Details) {
        let base = &self.base;
        let heated;
        let (thermal, densities) = if base.is_heated {
            let kelvin = Dual { value: base.heating.actual + point.rise, slope: [point.polarity] };
            let nominal = base.heating.nominal;
            heated = Thermal::new(&card.base, &base.size, kelvin, nominal);
            (&heated, Densities::new(&card.plain, &self.p, kelvin, nominal))
        } else {
            (&base.thermal, self.densities)
        };
        let setup = base.setup(&card.base, thermal, point.contact);
        let [gate, drain, body, substrate] = point.core();
        let seen = Seen { gate: setup.depleted_gate(gate), drain, body, substrate };
        let at = self.film.potentials(&setup, &self.p, &seen, card.is_full);
        let channel = self.channel(&setup, seen, &at);
        let mut result = Evaluation {
            threshold: channel.threshold.voltage.value,
            current: channel.current,
            power: channel.current * drain,
            bipolar: Dual::constant(0.0),
            junctions: [Dual::constant(0.0); 2],
            surface: [NONE; 2],
            impact: NONE,
            impact_by_bipolar: Dual::constant(0.0),
            tunnelling: [NONE; 3],
            contact: None,
            charges: None,
        };
        let mut diffusion = [Dual::constant(0.0); 2];
        if !card.is_full {
            let volts = point.junctions();
            let leaking = leakage(&setup, &self.p, &densities, volts, base.no_bipolar);
            diffusion = leaking.diffusion;
            let gates = [seen.gate; 2];
            let ends = [&base.fixed.ends[0], &base.fixed.ends[1]];
            let surface = setup.surfaces(&seen, gates, ends);
            self.add_leakage(&mut result, &leaking, surface);
            result.impact = impact(&setup, &self.p, &channel);
            result.contact = point.contact_voltage.map(|volts| to_contact(&at, volts, self.body));
        }
        if point.stores {
            let charging = Charging {
                setup: &setup,
                film: &self.film,
                at: &at,
                channel: &channel,
                coupling: self.p.kb3,
                is_full: card.is_full,
            };
            let volts = point.junctions();
            let junctions = [0, 1].map(|end: usize| {
                if card.is_full {
                    return Dual::constant(0.0);
                }
                charging.junction(volts[end], diffusion[end])
            });
            result.charges = Some(Stored { nodes: charging.charges(), junctions, channel: 0.0 });
        }
        (result, Details { channel, gate: gate.value })
    }

    fn overlap(&self, end: usize, volts: Dual<1>) -> Dual<1> {
        self.base.overlap(end, volts)
    }

    fn overlap_of_substrate(&self, card: &Card) -> f64 {
        self.base.overlap_of_substrate(&card.base)
    }

    fn back(&self, card: &Card, end: usize, volts: Dual<1>) -> Dual<1> {
        self.base.back(&card.base, end, volts)
    }

    fn series(&self, card: &Card, end: usize, volts: [f64; 2], rise: Option<f64>) -> Dual<3> {
        self.base.series(&card.base, end, volts, rise)
    }

    fn gate(&self) -> f64 {
        self.base.gate()
    }

    fn gate_channel(&self, details: &Details) -> D {
        self.base.gate_channel(details)
    }

    fn body(&self) -> (f64, [f64; 2]) {
        self.base.body()
    }

    fn through_contact(&self, _card: &Card, _volts: Dual<2>, _rise: Option<f64>) -> Dual<2> {
        Dual::constant(0.0)
    }

    fn heat(&self) -> [f64; 2] {
        self.heat
    }

    fn noise(
        &self,
        card: &Card,
        details: &Details,
        evaluation: &Evaluation,
        rise: f64,
    ) -> ChannelNoise {
        self.base.noise(&card.base, details, evaluation, rise)
    }

    fn query(&self, details: &Details, name: Query) -> f64 {
        self.base.query(details, name)
    }
}

impl Model {
    fn add_leakage(&self, result: &mut Evaluation, leaking: &Leakage, surface: [D; 2]) {
        result.bipolar = leaking.bipolar;
        result.junctions = leaking.junctions;
        result.surface = surface.map(|current| current + leaking.constant);
    }
}
